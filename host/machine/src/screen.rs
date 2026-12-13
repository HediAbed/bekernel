use std::rc::Rc;

use device_kit::number::exact_u64;
use host_browser::{BrowserPlatform, Handle, NotifyPair, PlatformMemory, SharedFrames};
use host_core::{
    DisplayMode, DisplaySize, FramePublisher, FrameServed, GpuModel, IRQ_VIRTIO, Runtime, VirtioBus,
};

const NO_SIDE: u32 = 0;

pub type FrameSink = Rc<dyn Fn(Handle, usize)>;

pub struct Screen {
    platform: Rc<BrowserPlatform>,
    bus: VirtioBus<PlatformMemory>,
    frames: FramePublisher<SharedFrames>,
    changed: Option<NotifyPair>,
    buffered: Option<FrameSink>,
    announced: u64,
}

impl std::fmt::Debug for Screen {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Screen")
    }
}

impl Screen {
    pub fn new(platform: &Rc<BrowserPlatform>) -> Self {
        let log = Rc::clone(platform);
        Self {
            platform: Rc::clone(platform),
            bus: VirtioBus::new(
                PlatformMemory::new(Rc::clone(platform), IRQ_VIRTIO),
                Box::new(move |line| log.log(line)),
            ),
            frames: FramePublisher::default(),
            changed: None,
            buffered: None,
            announced: 0,
        }
    }

    pub fn enable_display(&mut self, size: DisplaySize, dpi: Option<f64>, changed: NotifyPair) {
        self.bus.add(Box::new(GpuModel::new(size, dpi)));
        self.changed = Some(changed);
    }

    pub fn enable_frames(&mut self, buffered: FrameSink) {
        self.buffered = Some(buffered);
    }

    pub fn init(&mut self, index: i32) -> i32 {
        self.bus.init(index)
    }

    pub fn features(&self, device: i32) -> i64 {
        self.bus.features(device)
    }

    pub fn set_features(&mut self, device: i32, features: i64) -> i32 {
        self.bus.set_features(device, features)
    }

    pub fn config(&mut self, device: i32, offset: i32, buffer: i64, length: i32, write: i32) {
        self.bus.config(device, offset, buffer, length, write);
    }

    pub fn status(&mut self, device: i32, status: i32) {
        self.bus.status(device, status);
        self.announce();
    }

    pub fn queue_max(&self, device: i32, index: i32) -> i32 {
        self.bus.queue_max(device, index)
    }

    pub fn queue_set(&mut self, device: i32, index: i32, num: i32, desc: i64, avail: i64, used: i64) -> i32 {
        self.bus.queue_set(device, index, num, desc, avail, used)
    }

    pub fn notify(&mut self, device: i32, index: i32) {
        self.bus.notify(device, index);
        self.announce();
    }

    pub fn interrupt(&mut self, device: i32) -> i32 {
        self.bus.interrupt(device)
    }

    pub fn resize(&mut self, size: DisplaySize, dpi: Option<f64>, hotplug: bool) {
        self.bus.set_display_dpi(dpi);
        if hotplug {
            self.bus.resize_display(size);
        } else {
            self.bus.set_display_size(size);
        }
    }

    pub fn mode(&self) -> Option<DisplayMode> {
        self.bus.display().and_then(host_core::DisplayModel::mode)
    }

    pub fn serve(&mut self, running: bool, ran: f64) -> FrameServed {
        let ran = exact_u64(ran).unwrap_or_default();
        self.frames.serve(self.bus.display(), running, ran)
    }

    fn announce(&mut self) {
        let Some(display) = self.bus.display() else { return };
        let changes = display.changes();
        if changes == self.announced {
            return;
        }
        self.announced = changes;
        let mode = display.mode();
        if let (Some(mode), Some(buffered)) = (mode, self.buffered.clone()) {
            self.adopt_buffer(mode, &buffered);
        }
        if let Some(changed) = self.changed.clone() {
            let side = |pick: fn(DisplayMode) -> u32| mode.map_or(NO_SIDE, pick);
            changed(side(|mode| mode.width), side(|mode| mode.height));
        }
    }

    fn adopt_buffer(&mut self, mode: DisplayMode, buffered: &FrameSink) {
        let own = self.platform.own();
        let capacity = self.frames.adopt_mode(mode, |length| SharedFrames::allocate(own, length));
        if let (Some(capacity), Some(frames)) = (capacity, self.frames.memory()) {
            buffered(frames.handle(), capacity);
        }
    }
}
