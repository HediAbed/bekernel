use std::rc::Rc;

use host_browser::abi;
use host_browser::{Event, Handle, SharedRing, describe_error, on, request};
use host_core::{SOUND_RING_RATE_HZ, SoundRingReader};

use crate::page::Page;
use crate::platform::platform;

const RUNNING: i32 = 1;

#[derive(Debug)]
pub struct AudioState {
    pub ring: Handle,
    context: Option<Handle>,
    starting: bool,
    connected: bool,
    unavailable: bool,
}

impl AudioState {
    pub const fn new(ring: Handle) -> Self {
        Self { ring, context: None, starting: false, connected: false, unavailable: false }
    }
}

impl Page {
    fn consumer(&self) -> SoundRingReader<SharedRing> {
        SoundRingReader::new(SharedRing::new(self.audio.borrow().ring, platform().own()))
    }

    pub fn start_audio_on_action(self: &Rc<Self>) {
        let (unavailable, starting, context) = {
            let state = self.audio.borrow();
            (state.unavailable, state.starting, state.context)
        };
        if unavailable || starting {
            return;
        }
        match context {
            None => self.create_audio(),
            Some(context) if abi::audio_state_of(context) != RUNNING => abi::resume_audio(context),
            Some(_) => {}
        }
    }

    fn create_audio(self: &Rc<Self>) {
        if !abi::has_audio() {
            self.audio_failed("the browser does not support audio worklets");
            return;
        }
        self.audio.borrow_mut().starting = true;
        let weak = Rc::downgrade(self);
        let tag = on(move |_: Event| {
            if let Some(page) = weak.upgrade() {
                page.follow_audio();
            }
        });
        match abi::create_audio(SOUND_RING_RATE_HZ, tag) {
            Ok(context) => {
                self.audio.borrow_mut().context = Some(context);
                abi::resume_audio(context);
                self.connect_audio(context);
            }
            Err(error) => {
                self.audio.borrow_mut().starting = false;
                let text = describe_error(error);
                abi::release(error);
                self.audio_failed(&text);
            }
        }
    }

    fn connect_audio(self: &Rc<Self>, context: Handle) {
        let ring = self.audio.borrow().ring;
        let (tag, connected) = request(|event| (!event.failed).then_some(()).ok_or(event.keep()));
        abi::connect_audio(context, ring, tag);
        let page = Rc::clone(self);
        host_browser::executor().spawn(async move {
            let outcome = connected.await;
            page.audio.borrow_mut().starting = false;
            match outcome {
                Ok(()) => {
                    page.audio.borrow_mut().connected = true;
                    page.follow_audio();
                }
                Err(error) => {
                    let text = describe_error(error);
                    abi::release(error);
                    page.audio_failed(&text);
                }
            }
        });
    }

    fn follow_audio(&self) {
        let (context, connected) = {
            let state = self.audio.borrow();
            (state.context, state.connected)
        };
        let running = context.is_some_and(|context| abi::audio_state_of(context) == RUNNING);
        let consumer = self.consumer();
        if connected && running {
            consumer.attach();
        } else {
            consumer.detach();
        }
    }

    fn audio_failed(&self, reason: &str) {
        self.audio.borrow_mut().unavailable = true;
        self.consumer().detach();
        abi::write_console(abi::ConsoleLevel::Info, &format!("[audio] no sound: {reason}"));
    }

    pub fn dispose_audio(&self) {
        self.consumer().detach();
        let context = self.audio.borrow_mut().context.take();
        if let Some(context) = context {
            abi::close_audio(context);
        }
    }
}
