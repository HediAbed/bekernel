use device_kit::Host;

use crate::backing::Backing;
use crate::device::{Answers, BackendAnswer, BackendScanout, Environment, Gpu, Scanout};
use crate::effect::{Effect, Mode};
use crate::error::GpuError;
use crate::limits::{
    MAX_BACKING_ENTRIES, MAX_HOST_BYTES, MAX_RESOURCE_DIMENSION, MAX_RESOURCES, MAX_TOTAL_BACKING_ENTRIES,
};
use crate::resource::Resource;
use crate::size::{Size, to_uint32};
use crate::step::{Completion, Disposition, Need, Progress, Step};
use crate::transfer::copy_rect;
use crate::wire::{
    self, BYTES_PER_PIXEL, Fields, HEADER_BYTES, Rect, command_type, command_type_of, is_fenced,
};

const EDID_REQUEST_BYTES: u64 = HEADER_BYTES as u64 + 8;
const CAPSET_REQUEST_BYTES: u64 = HEADER_BYTES as u64 + 4;
const CREATE_REQUEST_BYTES: u64 = HEADER_BYTES as u64 + 16;
const RESOURCE_REQUEST_BYTES: u64 = HEADER_BYTES as u64 + 8;
const SCANOUT_REQUEST_BYTES: u64 = HEADER_BYTES as u64 + 24;
const TRANSFER_REQUEST_BYTES: u64 = HEADER_BYTES as u64 + 32;
const FLUSH_REQUEST_BYTES: u64 = HEADER_BYTES as u64 + 24;
const BODY: usize = HEADER_BYTES;
const FORMAT_AT: usize = BODY + 4;
const WIDTH_AT: usize = BODY + 8;
const HEIGHT_AT: usize = BODY + 12;
const COUNT_AT: usize = BODY + 4;
const SCANOUT_ID_AT: usize = BODY + 16;
const SCANOUT_RESOURCE_AT: usize = BODY + 20;
const TRANSFER_OFFSET_AT: usize = BODY + 16;
const TRANSFER_RESOURCE_AT: usize = BODY + 24;
const FLUSH_RESOURCE_AT: usize = BODY + 16;
const ONLY_SCANOUT: u32 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Halt {
    Need(Need),
    Fail(GpuError),
}

impl From<GpuError> for Halt {
    fn from(error: GpuError) -> Self {
        Self::Fail(error)
    }
}

type Handled = Result<Disposition, Halt>;

fn nodata() -> Disposition {
    Disposition::Respond(wire::nodata())
}

impl Gpu {
    pub fn command(&mut self, request: &[u8], environment: &Environment, host: &mut impl Host) -> Step {
        self.stats.commands += 1;
        self.fenced = is_fenced(request);
        self.run(request, environment, host)
    }

    pub fn resume(&mut self, environment: &Environment, host: &mut impl Host) -> Step {
        match self.suspended.take() {
            Some(request) => self.run(&request, environment, host),
            None => self.failed_step(),
        }
    }

    fn run(&mut self, request: &[u8], environment: &Environment, host: &mut impl Host) -> Step {
        let mut effects = Vec::new();
        let progress = match self.handle(request, environment, host, &mut effects) {
            Ok(disposition) => Progress::Done(Completion { effects, disposition }),
            Err(Halt::Need(need)) => {
                self.suspended = Some(request.to_vec());
                return Step { fenced: self.fenced, progress: Progress::Need(need) };
            }
            Err(Halt::Fail(error)) => {
                self.stats.errors += 1;
                let response = wire::response(error.response_type(), HEADER_BYTES);
                Progress::Done(Completion { effects, disposition: Disposition::Respond(response) })
            }
        };
        self.answers = Answers::default();
        Step { fenced: self.fenced, progress }
    }

    fn handle(
        &mut self,
        request: &[u8],
        environment: &Environment,
        host: &mut impl Host,
        effects: &mut Vec<Effect>,
    ) -> Handled {
        match command_type_of(request)? {
            command_type::GET_DISPLAY_INFO => self.display_info(),
            command_type::GET_EDID => self.edid(request),
            command_type::GET_CAPSET_INFO => self.capset_info(request, environment),
            command_type::RESOURCE_CREATE_2D => self.create(request),
            command_type::RESOURCE_UNREF => self.unref(request, effects),
            command_type::RESOURCE_ATTACH_BACKING => self.attach(request, environment),
            command_type::RESOURCE_DETACH_BACKING => self.detach(request),
            command_type::SET_SCANOUT => self.set_scanout_command(request, host, effects),
            command_type::TRANSFER_TO_HOST_2D => self.transfer(request, host),
            command_type::RESOURCE_FLUSH => self.flush(request, effects),
            _ => self.hand_to_backend(GpuError::Unspecified),
        }
    }

    fn hand_to_backend(&mut self, refusal: GpuError) -> Handled {
        if !self.has_backend {
            return Err(refusal.into());
        }
        self.stats.backend += 1;
        Ok(Disposition::Backend)
    }

    fn take_size(&mut self, edid: bool) -> Result<(Size, Vec<u8>), Halt> {
        self.answers.size.take().ok_or(Halt::Need(Need::Size { edid }))
    }

    fn display_info(&mut self) -> Handled {
        let (size, _) = self.take_size(false)?;
        self.told = Some(size);
        Ok(Disposition::Respond(wire::display_info(to_uint32(size.width), to_uint32(size.height))))
    }

    fn edid(&mut self, request: &[u8]) -> Handled {
        let fields = Fields::require(request, EDID_REQUEST_BYTES)?;
        if fields.u32_at(BODY) != ONLY_SCANOUT {
            return Err(GpuError::InvalidScanout.into());
        }
        let (_, block) = self.take_size(true)?;
        Ok(Disposition::Respond(wire::edid(&block)))
    }

    fn capset_info(&mut self, request: &[u8], environment: &Environment) -> Handled {
        let fields = Fields::require(request, CAPSET_REQUEST_BYTES)?;
        if f64::from(fields.u32_at(BODY)) >= environment.capset_count {
            return Err(GpuError::InvalidParameter.into());
        }
        self.hand_to_backend(GpuError::InvalidParameter)
    }

    fn create(&mut self, request: &[u8]) -> Handled {
        let fields = Fields::require(request, CREATE_REQUEST_BYTES)?;
        let (id, format) = (fields.u32_at(BODY), fields.u32_at(FORMAT_AT));
        let (width, height) = (fields.u32_at(WIDTH_AT), fields.u32_at(HEIGHT_AT));
        if id == 0 || self.resources.contains_key(&id) {
            return Err(GpuError::InvalidResource.into());
        }
        let order = self.formats.order(format).ok_or(GpuError::InvalidParameter)?;
        if width == 0 || height == 0 || width > MAX_RESOURCE_DIMENSION || height > MAX_RESOURCE_DIMENSION {
            return Err(GpuError::InvalidParameter.into());
        }
        if self.resources.len() >= MAX_RESOURCES || self.resources.try_reserve(1).is_err() {
            return Err(GpuError::OutOfMemory.into());
        }
        self.resources
            .insert(id, Resource { order, width, height, backing: None, host: None, hosted: false });
        Ok(nodata())
    }

    fn unref(&mut self, request: &[u8], effects: &mut Vec<Effect>) -> Handled {
        let id = Fields::require(request, RESOURCE_REQUEST_BYTES)?.u32_at(BODY);
        if !self.resources.contains_key(&id) {
            if self.backend_scanout.is_some_and(|shown| shown.id == id) {
                self.set_scanout(None, effects);
            }
            return self.hand_to_backend(GpuError::InvalidResource);
        }
        if self.scanout.is_some_and(|shown| shown.resource == id) {
            self.set_scanout(None, effects);
        }
        effects.push(Effect::Forget(id));
        Ok(nodata())
    }

    fn attach(&mut self, request: &[u8], environment: &Environment) -> Handled {
        let fields = Fields::require(request, RESOURCE_REQUEST_BYTES)?;
        let id = fields.u32_at(BODY);
        let Some(held) = self.resources.get(&id).map(Resource::backing_entries) else {
            return self.hand_to_backend(GpuError::InvalidResource);
        };
        let free = MAX_TOTAL_BACKING_ENTRIES.saturating_sub(self.backing_entries.saturating_sub(held));
        let budget = MAX_BACKING_ENTRIES.min(free);
        let backing = Backing::parse(request, fields.u32_at(COUNT_AT), environment.memory_size, budget)?;
        if let Some(resource) = self.resources.get_mut(&id) {
            self.backing_entries = self.backing_entries - held + backing.entries().len();
            resource.backing = Some(backing);
        }
        Ok(nodata())
    }

    fn detach(&mut self, request: &[u8]) -> Handled {
        let id = Fields::require(request, RESOURCE_REQUEST_BYTES)?.u32_at(BODY);
        match self.resources.get_mut(&id) {
            Some(resource) => {
                self.backing_entries -= resource.backing_entries();
                resource.backing = None;
            }
            None => return self.hand_to_backend(GpuError::InvalidResource),
        }
        Ok(nodata())
    }

    fn set_scanout_command(
        &mut self,
        request: &[u8],
        host: &mut impl Host,
        effects: &mut Vec<Effect>,
    ) -> Handled {
        let fields = Fields::require(request, SCANOUT_REQUEST_BYTES)?;
        let rect = fields.rect_at(BODY);
        let (scanout, id) = (fields.u32_at(SCANOUT_ID_AT), fields.u32_at(SCANOUT_RESOURCE_AT));
        if scanout != ONLY_SCANOUT {
            return Err(GpuError::InvalidScanout.into());
        }
        if id == 0 || rect.is_empty() {
            self.set_scanout(None, effects);
            return if self.has_backend { self.hand_to_backend(GpuError::Unspecified) } else { Ok(nodata()) };
        }
        if self.resources.contains_key(&id) {
            self.scan_out_resource(id, rect, host, effects)
        } else {
            self.scan_out_backend(id, rect, effects)
        }
    }

    fn scan_out_backend(&mut self, id: u32, rect: Rect, effects: &mut Vec<Effect>) -> Handled {
        if !self.has_backend {
            return Err(GpuError::InvalidResource.into());
        }
        let answer = self.answers.backend_resource.take().ok_or(Halt::Need(Need::BackendResource { id }))?;
        let BackendAnswer::Found { width, height } = answer else {
            return Err(GpuError::InvalidResource.into());
        };
        if !rect.fits_numbers(width, height) {
            return Err(GpuError::InvalidParameter.into());
        }
        self.show_backend(BackendScanout { id, rect }, effects);
        self.hand_to_backend(GpuError::InvalidResource)
    }

    fn scan_out_resource(
        &mut self,
        id: u32,
        rect: Rect,
        host: &mut impl Host,
        effects: &mut Vec<Effect>,
    ) -> Handled {
        let Some(resource) = self.resources.get(&id) else {
            return Err(GpuError::InvalidResource.into());
        };
        let (width, height) = (resource.width, resource.height);
        let (counted, kept) = (!resource.hosted, resource.host.is_some());
        if !rect.fits(width, height) {
            return Err(GpuError::InvalidParameter.into());
        }
        if !kept {
            self.allocate_host(id)?;
            self.fill_host(host, id, Rect { x: 0, y: 0, width, height }, 0, counted)?;
        }
        self.set_scanout(Some(Scanout { resource: id, rect }), effects);
        Ok(nodata())
    }

    fn transfer(&mut self, request: &[u8], host: &mut impl Host) -> Handled {
        let fields = Fields::require(request, TRANSFER_REQUEST_BYTES)?;
        let (rect, offset) = (fields.rect_at(BODY), fields.u64_at(TRANSFER_OFFSET_AT));
        let id = fields.u32_at(TRANSFER_RESOURCE_AT);
        let Some(resource) = self.resources.get(&id) else {
            return self.hand_to_backend(GpuError::InvalidResource);
        };
        if !rect.fits(resource.width, resource.height) {
            return Err(GpuError::InvalidParameter.into());
        }
        let hosted = resource.hosted;
        self.stats.transfers += 1;
        if hosted {
            self.fill_host(host, id, rect, offset, true)?;
        }
        Ok(nodata())
    }

    fn flush(&mut self, request: &[u8], effects: &mut Vec<Effect>) -> Handled {
        let fields = Fields::require(request, FLUSH_REQUEST_BYTES)?;
        let (rect, id) = (fields.rect_at(BODY), fields.u32_at(FLUSH_RESOURCE_AT));
        if self.resources.contains_key(&id) {
            if self.scanout.is_some_and(|shown| shown.resource == id) {
                self.count_flush(rect, effects);
            }
            return Ok(nodata());
        }
        if self.backend_scanout.is_some_and(|shown| shown.id == id) {
            self.count_flush(rect, effects);
        }
        self.hand_to_backend(GpuError::InvalidResource)
    }

    fn count_flush(&mut self, rect: Rect, effects: &mut Vec<Effect>) {
        self.stats.flushes += 1;
        effects.push(Effect::Flush(rect));
    }

    fn allocate_host(&mut self, id: u32) -> Result<(), GpuError> {
        let Some(resource) = self.resources.get_mut(&id) else { return Ok(()) };
        let bytes = u64::from(resource.width) * u64::from(resource.height) * BYTES_PER_PIXEL;
        if self.host_bytes.saturating_add(bytes) > MAX_HOST_BYTES {
            return Err(GpuError::OutOfMemory);
        }
        let length = usize::try_from(bytes).map_err(|_| GpuError::OutOfMemory)?;
        let mut image = Vec::new();
        image.try_reserve_exact(length).map_err(|_| GpuError::OutOfMemory)?;
        image.resize(length, 0);
        resource.host = Some(image);
        resource.hosted = true;
        self.host_bytes += bytes;
        Ok(())
    }

    fn release_host(&mut self, id: u32) {
        let Some(resource) = self.resources.get_mut(&id) else { return };
        self.host_bytes = self.host_bytes.saturating_sub(resource.host_bytes());
        resource.host = None;
    }

    fn fill_host(
        &mut self,
        host: &mut impl Host,
        id: u32,
        rect: Rect,
        offset: u64,
        counted: bool,
    ) -> Result<(), GpuError> {
        let Some(resource) = self.resources.get_mut(&id) else { return Ok(()) };
        if resource.backing.as_ref().is_none_or(Backing::is_empty) {
            return Ok(());
        }
        copy_rect(host, resource, rect, offset)?;
        if counted {
            self.stats.transfer_bytes += u64::from(rect.width) * BYTES_PER_PIXEL * u64::from(rect.height);
        }
        Ok(())
    }

    pub(crate) fn set_scanout(&mut self, next: Option<Scanout>, effects: &mut Vec<Effect>) {
        let was = std::mem::replace(&mut self.scanout, next);
        if let Some(left) = was.filter(|left| next.is_none_or(|shown| shown.resource != left.resource)) {
            self.release_host(left.resource);
        }
        let left_backend = self.backend_scanout.take().is_some();
        let Some(shown) = next else {
            if left_backend || was.is_some() {
                effects.push(Effect::ClearDisplay);
            }
            return;
        };
        if was == Some(shown) {
            return;
        }
        let Some(resource) = self.resources.get(&shown.resource) else { return };
        let stride = u64::from(resource.width) * BYTES_PER_PIXEL;
        let mode = Mode { width: shown.rect.width, height: shown.rect.height, stride };
        let start = u64::from(shown.rect.y) * stride + u64::from(shown.rect.x) * BYTES_PER_PIXEL;
        effects.push(Effect::ShowResource { resource: shown.resource, mode, start });
    }

    fn show_backend(&mut self, shown: BackendScanout, effects: &mut Vec<Effect>) {
        let was = self.backend_scanout.replace(shown);
        if let Some(left) = self.scanout.take() {
            self.release_host(left.resource);
        }
        if was != Some(shown) {
            effects.push(Effect::ShowBackend { mode: Mode::backend(shown.rect) });
        }
    }
}
