use std::cell::{Cell, RefCell};
use std::rc::Rc;

use host_browser::Handle;
use host_core::{DisplayMode, HeldKeys, WheelAccumulator};

use crate::audio::AudioState;
use crate::clipboard::ClipboardState;
use crate::session::Session;
use crate::status::Status;

#[derive(Debug, Default)]
pub struct ScreenState {
    pub image: Vec<u8>,
    pub mode: Option<DisplayMode>,
    pub shown: Option<i32>,
    pub picture_shown: bool,
    pub frame: Option<u32>,
    pub resize_timer: Option<u32>,
    pub observer: Option<Handle>,
    pub attached: bool,
}

#[derive(Debug, Default)]
pub struct InputState {
    pub listeners: Vec<Handle>,
    pub keys: HeldKeys,
    pub wheel: WheelAccumulator,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Tags {
    pub frame: u32,
    pub resize: u32,
    pub release_key: u32,
}

pub struct Page {
    pub status: Rc<Status>,
    pub canvas: Handle,
    pub context: Handle,
    pub screen: RefCell<ScreenState>,
    pub session: RefCell<Option<Rc<Session>>>,
    pub input: RefCell<InputState>,
    pub clipboard: RefCell<ClipboardState>,
    pub audio: RefCell<AudioState>,
    pub tags: Cell<Tags>,
    pub actions: RefCell<Vec<Handle>>,
}

impl std::fmt::Debug for Page {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Page")
    }
}

impl Page {
    pub fn new(status: Rc<Status>, canvas: Handle, context: Handle, ring: Handle) -> Rc<Self> {
        Rc::new(Self {
            status,
            canvas,
            context,
            screen: RefCell::default(),
            session: RefCell::new(None),
            input: RefCell::default(),
            clipboard: RefCell::default(),
            audio: RefCell::new(AudioState::new(ring)),
            tags: Cell::new(Tags::default()),
            actions: RefCell::new(Vec::new()),
        })
    }

    pub fn session(&self) -> Option<Rc<Session>> {
        self.session.borrow().clone()
    }
}
