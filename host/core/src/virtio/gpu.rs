use device_virtio::Memory;
use device_virtio_gpu::{
    Disposition, Effect, Environment, Formats, Gpu, HEADER_BYTES, Mode, Need, Progress, Size as GpuSize,
    Step, copy_fence, max_request_bytes,
};

use super::bus::{QueueAccess, VirtioModel};
use crate::display::{DisplayMode, DisplayModel, DisplaySize, Scanout, fit_gpu_size, make_edid};

const VIRTIO_ID_GPU: u32 = 16;
const CONTROL_QUEUE_SIZE: u32 = 256;
const CURSOR_QUEUE_SIZE: u32 = 16;
const CURSOR_QUEUE: usize = 1;
const QUEUE_COUNT: usize = 2;
const NO_CAPSETS: u32 = 0;
const NO_BACKEND: u64 = 0;
const FORMAT_WORDS: [u32; 32] =
    [1, 0, 1, 2, 2, 0, 1, 2, 3, 3, 2, 1, 4, 3, 2, 1, 67, 2, 1, 0, 68, 1, 2, 3, 121, 1, 2, 3, 134, 2, 1, 0];

#[derive(Debug, Clone, Copy)]
struct Shown {
    resource: u32,
    mode: Mode,
    start: u64,
}

#[derive(Debug)]
pub struct GpuModel {
    gpu: Gpu,
    display: DisplaySize,
    dpi: Option<f64>,
    shown: Option<Shown>,
    changes: u64,
    request_limit: usize,
    queue_sizes: [u32; QUEUE_COUNT],
}

impl GpuModel {
    #[must_use]
    pub fn new(display: DisplaySize, dpi: Option<f64>) -> Self {
        Self {
            gpu: Gpu::new(Formats::from_words(&FORMAT_WORDS), false),
            display,
            dpi,
            shown: None,
            changes: 0,
            request_limit: max_request_bytes(),
            queue_sizes: [CONTROL_QUEUE_SIZE, CURSOR_QUEUE_SIZE],
        }
    }

    fn gpu_size(&self) -> GpuSize {
        let fitted = fit_gpu_size(self.display);
        GpuSize { width: f64::from(fitted.width), height: f64::from(fitted.height), dpi: self.dpi }
    }

    fn supply_size(&mut self, edid: bool) {
        let block = if edid { make_edid(fit_gpu_size(self.display), self.dpi) } else { Vec::new() };
        self.gpu.supply_size(self.gpu_size(), block);
    }

    fn apply(&mut self, effects: &[Effect]) {
        for effect in effects {
            match effect {
                Effect::Forget(resource) => self.gpu.forget(*resource),
                Effect::ClearDisplay => {
                    if self.shown.take().is_some() {
                        self.changes += 1;
                    }
                }
                Effect::ShowResource { resource, mode, start } => {
                    self.shown = Some(Shown { resource: *resource, mode: *mode, start: *start });
                    self.changes += 1;
                }
                Effect::ShowBackend { .. } | Effect::Flush(_) => {}
            }
        }
    }

    fn run(&mut self, request: &[u8], memory: &mut impl Memory) -> (bool, Vec<u8>) {
        let environment = Environment { memory_size: memory.size(), capset_count: f64::from(NO_CAPSETS) };
        let mut step: Step = self.gpu.command(request, &environment, memory);
        let fenced = step.fenced;
        loop {
            match step.progress {
                Progress::Need(Need::Size { edid }) => {
                    self.supply_size(edid);
                    step = self.gpu.resume(&environment, memory);
                }
                Progress::Need(Need::BackendResource { .. }) => return (fenced, self.gpu.fail()),
                Progress::Done(completion) => {
                    self.apply(&completion.effects);
                    let response = match completion.disposition {
                        Disposition::Respond(bytes) => bytes,
                        Disposition::Backend => Gpu::unspecified(),
                    };
                    return (fenced, response);
                }
            }
        }
    }

    fn answer(&mut self, request: &[u8], memory: &mut impl Memory) -> Vec<u8> {
        let (fenced, mut response) = self.run(request, memory);
        if fenced && response.len() >= HEADER_BYTES {
            copy_fence(request, &mut response);
        }
        response
    }

    fn drain_control<M: Memory>(&mut self, access: &mut QueueAccess<'_, M>) -> Result<(), String> {
        while let Some(chain) = access.pop().map_err(|error| error.to_string())? {
            let request = access.read(&chain, self.request_limit)?;
            let response = self.answer(&request, access.memory());
            let written = access.write(&chain, &response)?;
            access.push(&chain, written)?;
        }
        Ok(())
    }

    fn drain_cursor<M: Memory>(&mut self, access: &mut QueueAccess<'_, M>) -> Result<(), String> {
        while let Some(chain) = access.pop().map_err(|error| error.to_string())? {
            self.gpu.cursor_taken();
            access.push(&chain, 0)?;
        }
        Ok(())
    }
}

impl DisplayModel for GpuModel {
    fn mode(&self) -> Option<DisplayMode> {
        self.shown.map(|shown| DisplayMode { width: shown.mode.width, height: shown.mode.height })
    }

    fn changes(&self) -> u64 {
        self.changes
    }

    fn scanout(&self) -> Option<Scanout<'_>> {
        let shown = self.shown?;
        let pixels = self.gpu.host_view(shown.resource)?.get(usize::try_from(shown.start).ok()?..)?;
        let mode = DisplayMode { width: shown.mode.width, height: shown.mode.height };
        Some(Scanout { mode, stride: shown.mode.stride, pixels })
    }

    fn set_dpi(&mut self, dpi: Option<f64>) {
        self.dpi = dpi;
    }

    fn set_size(&mut self, size: DisplaySize) {
        self.display = size;
    }

    fn resize(&mut self, size: DisplaySize) -> bool {
        self.display = size;
        self.gpu.display_changed(self.gpu_size(), false)
    }
}

impl<M: Memory> VirtioModel<M> for GpuModel {
    fn display(&self) -> Option<&dyn DisplayModel> {
        Some(self)
    }

    fn display_mut(&mut self) -> Option<&mut dyn DisplayModel> {
        Some(self)
    }

    fn device_id(&self) -> u32 {
        VIRTIO_ID_GPU
    }

    fn queue_sizes(&self) -> &[u32] {
        &self.queue_sizes
    }

    fn features(&self) -> u64 {
        Gpu::features(NO_BACKEND)
    }

    fn config(&self) -> Vec<u8> {
        self.gpu.config(NO_CAPSETS)
    }

    fn config_write(&mut self, offset: u32, data: &[u8]) {
        self.gpu.config_write(f64::from(offset), data);
    }

    fn reset(&mut self) {
        let effects = self.gpu.reset();
        self.apply(&effects);
    }

    fn notify(&mut self, queue: usize, access: &mut QueueAccess<'_, M>) -> Result<(), String> {
        if queue == CURSOR_QUEUE { self.drain_cursor(access) } else { self.drain_control(access) }
    }
}
