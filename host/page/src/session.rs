use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use host_browser::{BrowserControl, BrowserFrames, Endpoint, EndpointFailure, Handle, abi, on};
use host_core::{
    BootStage, CONTROL_SIZE, ControlWriter, DisplayMode, ExitInfo, ExitKind, FrameReader, FrameShape,
    FromWorker, Notify, Progress, Pump, RemoteEvdev, ToWorker, Wire,
};

use crate::config::RETRY_MS;
use crate::console::ConsoleLoop;
use crate::platform::platform;

const FATAL_CODE: i32 = 255;
const BOOT_FAILURE_CODE: i32 = 1;
const NO_TOKEN: u32 = 0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootFailure {
    pub stage: BootStage,
    pub message: String,
}

pub struct Hooks {
    pub progress: Box<dyn Fn(&Progress)>,
    pub display: Box<dyn Fn(Option<DisplayMode>)>,
    pub input: Box<dyn Fn(bool, bool)>,
    pub disk_error: Box<dyn Fn(&str)>,
    pub clipboard_text: Box<dyn Fn(&str)>,
    pub log: Box<dyn Fn(&str)>,
}

type Sent = Box<dyn FnOnce(Result<(), String>)>;
pub type OutputListener = Box<dyn Fn(&[u8])>;

pub struct Session {
    endpoint: Endpoint,
    hooks: Hooks,
    ready: Cell<bool>,
    outbox: RefCell<Vec<ToWorker>>,
    control_buffer: Handle,
    console_ring: Option<Handle>,
    control: RefCell<ControlWriter<BrowserControl>>,
    evdev: RefCell<RemoteEvdev>,
    frames: RefCell<FrameReader<BrowserFrames>>,
    mode: Cell<Option<DisplayMode>>,
    console: RefCell<Option<Rc<ConsoleLoop>>>,
    listeners: RefCell<Vec<OutputListener>>,
    pending: RefCell<Vec<(u32, Sent)>>,
    next_id: Cell<u32>,
    result: RefCell<Option<ExitInfo>>,
    started: Notify<Result<(), BootFailure>>,
    exited: Notify<ExitInfo>,
    retry_tag: Cell<u32>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Session")
    }
}

fn fatal(reason: String) -> ExitInfo {
    ExitInfo { code: FATAL_CODE, reason, kind: ExitKind::Fatal }
}

impl Session {
    pub fn open(hooks: Hooks, console_ring: Option<Handle>) -> Result<Rc<Self>, String> {
        let own = platform().own();
        let control_buffer = abi::new_shared_buffer(CONTROL_SIZE);
        let slot: Rc<RefCell<Weak<Self>>> = Rc::default();
        let (received, failed) = (Rc::clone(&slot), Rc::clone(&slot));
        let endpoint = Endpoint::worker(
            FromWorker::shape,
            Rc::new(move |wire| {
                let session = received.borrow().upgrade();
                if let Some(session) = session {
                    session.receive(&wire);
                }
            }),
            Rc::new(move |failure| {
                let session = failed.borrow().upgrade();
                if let Some(session) = session {
                    session.worker_failed(&failure);
                }
            }),
        )?;
        let session = Rc::new(Self {
            endpoint,
            hooks,
            ready: Cell::new(false),
            outbox: RefCell::new(Vec::new()),
            control_buffer,
            console_ring,
            control: RefCell::new(ControlWriter::new(BrowserControl::new(control_buffer, own))),
            evdev: RefCell::new(RemoteEvdev::default()),
            frames: RefCell::new(FrameReader::default()),
            mode: Cell::new(None),
            console: RefCell::new(None),
            listeners: RefCell::new(Vec::new()),
            pending: RefCell::new(Vec::new()),
            next_id: Cell::new(1),
            result: RefCell::new(None),
            started: Notify::new(),
            exited: Notify::new(),
            retry_tag: Cell::new(NO_TOKEN),
        });
        *slot.borrow_mut() = Rc::downgrade(&session);
        let retrying = Rc::downgrade(&session);
        session.retry_tag.set(on(move |_| {
            if let Some(session) = retrying.upgrade() {
                session.retry_events();
            }
        }));
        session.start_console(own);
        Ok(session)
    }

    fn start_console(self: &Rc<Self>, own: Handle) {
        let Some(ring) = self.console_ring else { return };
        let weak = Rc::downgrade(self);
        let deliver: Rc<dyn Fn(Vec<u8>)> = Rc::new(move |bytes| {
            if let Some(session) = weak.upgrade() {
                session.emit(&bytes);
            }
        });
        if let Some(console) = ConsoleLoop::start(ring, own, deliver) {
            *self.console.borrow_mut() = Some(console);
        }
    }

    pub const fn control_buffer(&self) -> Handle {
        self.control_buffer
    }

    pub fn is_over(&self) -> bool {
        self.result.borrow().is_some()
    }

    pub fn post(&self, message: ToWorker) {
        if self.is_over() {
            return;
        }
        if self.ready.get() {
            self.endpoint.post(&message.encode());
        } else {
            self.outbox.borrow_mut().push(message);
        }
    }

    pub fn started(&self) -> Notify<Result<(), BootFailure>> {
        self.started.clone()
    }

    pub fn exited(&self) -> Notify<ExitInfo> {
        self.exited.clone()
    }

    pub fn on_output(&self, listener: OutputListener) {
        self.listeners.borrow_mut().push(listener);
    }

    fn emit(&self, bytes: &[u8]) {
        for listener in self.listeners.borrow().iter() {
            listener(bytes);
        }
    }

    fn receive(self: &Rc<Self>, wire: &Wire) {
        match FromWorker::decode(wire) {
            Ok(message) => self.handle(message),
            Err(error) => (self.hooks.log)(&format!(
                "[host] the page received an invalid message from the kernel worker: {error}"
            )),
        }
    }

    fn handle(self: &Rc<Self>, message: FromWorker) {
        match message {
            FromWorker::Ready => self.worker_ready(),
            FromWorker::Output(bytes) => self.emit(&bytes),
            FromWorker::Log(text) => (self.hooks.log)(&text),
            FromWorker::Progress(progress) => (self.hooks.progress)(&progress),
            FromWorker::Started { .. } => self.started.settle(Ok(())),
            FromWorker::BootError { stage, message } => {
                self.started.settle(Err(BootFailure { stage, message: message.clone() }));
                self.finish(ExitInfo { code: BOOT_FAILURE_CODE, reason: message, kind: ExitKind::Fatal });
            }
            FromWorker::DiskError(failure) => (self.hooks.disk_error)(&failure.message),
            FromWorker::Display(mode) => {
                self.mode.set(mode);
                (self.hooks.display)(mode);
            }
            FromWorker::InputState(mask) => self.input_state(mask),
            FromWorker::FrameBuffer { buffer, capacity } => self.adopt_frames(buffer, capacity),
            FromWorker::ClipboardText(text) => (self.hooks.clipboard_text)(&text),
            FromWorker::ClipboardSent { id, error } => self.clipboard_sent(id, &error),
            FromWorker::Exit(info) => self.finish(info),
        }
    }

    fn worker_ready(&self) {
        self.ready.set(true);
        (self.hooks.progress)(&Progress::Worker);
        for message in std::mem::take(&mut *self.outbox.borrow_mut()) {
            self.post(message);
        }
    }

    fn worker_failed(&self, failure: &EndpointFailure) {
        (self.hooks.log)(&format!("[host] kernel worker error: {}", failure.described));
        self.finish(fatal(format!("kernel worker error: {}", failure.message)));
    }

    fn input_state(&self, mask: u32) {
        let (keyboard, tablet) = {
            let mut evdev = self.evdev.borrow_mut();
            evdev.set_mask(mask);
            (evdev.keyboard_open(), evdev.tablet_open())
        };
        (self.hooks.input)(keyboard, tablet);
    }

    fn adopt_frames(&self, buffer: Handle, capacity: u64) {
        let frames = BrowserFrames::new(buffer, platform().own());
        self.frames.borrow_mut().adopt(frames, usize::try_from(capacity).unwrap_or(usize::MAX));
    }

    pub fn abandon(&self, reason: String) {
        self.started.settle(Err(BootFailure { stage: BootStage::Boot, message: reason.clone() }));
        self.finish(ExitInfo { code: BOOT_FAILURE_CODE, reason, kind: ExitKind::Fatal });
    }

    fn finish(&self, result: ExitInfo) {
        if self.is_over() {
            return;
        }
        let console = self.console.borrow_mut().take();
        if let Some(console) = console {
            console.finish();
        }
        *self.result.borrow_mut() = Some(result.clone());
        self.control.borrow_mut().close();
        self.settle_clipboard();
        self.started.settle(Err(BootFailure { stage: BootStage::Boot, message: result.reason.clone() }));
        self.endpoint.terminate();
        self.exited.settle(result);
    }

    fn pumped(&self, pump: Pump) {
        if pump.kick {
            self.post(ToWorker::Kick);
        }
        if pump.retry {
            abi::schedule(RETRY_MS, self.retry_tag.get(), NO_TOKEN);
        }
    }

    fn retry_events(&self) {
        if self.is_over() {
            return;
        }
        let pump = self.control.borrow_mut().retry_fired();
        self.pumped(pump);
    }

    fn send_events(&self) {
        let events = self.evdev.borrow_mut().take_events();
        for event in events {
            let pump = self.control.borrow_mut().push(event);
            self.pumped(pump);
        }
    }

    pub fn key(&self, code: u32, down: bool) -> bool {
        let handled = self.evdev.borrow_mut().key(code, down);
        self.send_events();
        handled
    }

    pub fn tablet_button(&self, code: u32, down: bool) -> bool {
        let handled = self.evdev.borrow_mut().tablet_button(code, down);
        self.send_events();
        handled
    }

    pub fn move_to(&self, x: f64, y: f64) -> bool {
        let handled = self.evdev.borrow_mut().move_to(x, y);
        self.send_events();
        handled
    }

    pub fn tablet_wheel(&self, clicks: i32) -> bool {
        let handled = self.evdev.borrow_mut().tablet_wheel(clicks);
        self.send_events();
        handled
    }

    pub fn release_all(&self) {
        self.evdev.borrow_mut().release_all();
        self.send_events();
    }

    pub fn keyboard_open(&self) -> bool {
        self.evdev.borrow().keyboard_open()
    }

    pub fn tablet_open(&self) -> bool {
        self.evdev.borrow().tablet_open()
    }

    pub fn request_frame(&self) {
        if self.is_over() || self.mode.get().is_none() {
            return;
        }
        let kick = self.control.borrow_mut().want_frame();
        self.pumped(Pump { kick, retry: false });
    }

    pub fn acquire_frame(&self) {
        self.frames.borrow_mut().acquire();
    }

    pub fn frame_shape(&self) -> Option<FrameShape> {
        self.frames.borrow().shape()
    }

    pub fn read_frame(&self, shape: FrameShape, into: &mut [u8]) -> bool {
        if self.mode.get().is_none() {
            return false;
        }
        let read = self.frames.borrow().read(shape, into);
        if read {
            host_core::xrgb_to_rgba_in_place(&mut into[..shape.bytes()]);
        }
        read
    }

    pub fn update_display_size(&self, size: host_core::SizeRequest) {
        self.post(ToWorker::DisplaySize { size, hotplug: true });
    }

    pub fn sync(&self) {
        self.post(ToWorker::Sync);
    }

    pub fn send_clipboard(&self, text: &str) -> host_core::Completion<Result<(), String>> {
        let (sender, completion) = host_core::oneshot();
        if text.is_empty() || self.is_over() {
            sender.send(Ok(()));
            return completion;
        }
        let id = self.next_id.get();
        self.next_id.set(id.wrapping_add(1));
        self.pending.borrow_mut().push((id, Box::new(move |outcome| sender.send(outcome))));
        self.post(ToWorker::Clipboard { id, text: text.to_owned() });
        completion
    }

    fn clipboard_sent(&self, id: u32, error: &str) {
        let position = self.pending.borrow().iter().position(|(pending, _)| *pending == id);
        let Some(position) = position else { return };
        let (_, resolve) = self.pending.borrow_mut().remove(position);
        resolve(if error.is_empty() { Ok(()) } else { Err(error.to_owned()) });
    }

    fn settle_clipboard(&self) {
        for (_, resolve) in std::mem::take(&mut *self.pending.borrow_mut()) {
            resolve(Ok(()));
        }
    }

    pub fn report(&self, progress: &Progress) {
        (self.hooks.progress)(progress);
    }

    pub fn post_boot(&self, spec: host_core::BootSpec) {
        self.post(ToWorker::Boot(Box::new(spec)));
    }

    pub const fn console_ring(&self) -> Option<Handle> {
        self.console_ring
    }
}
