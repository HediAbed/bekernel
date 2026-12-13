use std::rc::Rc;

use host_browser::abi::{self, LISTEN_ACTIVE, LISTEN_CAPTURE};
use host_browser::{Event, Handle, on, prevent_default};
use host_core::{
    BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, KeyAction, Modifiers, aim, dom_code_to_linux, is_paste_chord,
    line_clicks,
};

use crate::config::{BROWSER_FULLSCREEN_KEY, HIDDEN_POINTER_CLASS, PASTE_EVENT_WAIT_MS};
use crate::events::{self, KEY_FOCUSED, KEY_REPEAT, KEY_UP, PointerEvent};
use crate::page::Page;

const PRIMARY_BUTTON_BIT: u32 = 1;
const SECONDARY_BUTTON_BIT: u32 = 2;
const AUXILIARY_BUTTON_BIT: u32 = 4;
const POINTER_BUTTONS: [(u32, u32); 3] =
    [(PRIMARY_BUTTON_BIT, BTN_LEFT), (SECONDARY_BUTTON_BIT, BTN_RIGHT), (AUXILIARY_BUTTON_BIT, BTN_MIDDLE)];
const DOM_DELTA_PIXEL: f64 = 0.0;
const NO_TOKEN: u32 = 0;
const WINDOW_EVENTS: [&str; 2] = ["keydown", "keyup"];

fn flag(flags: u32, bit: u32) -> bool {
    flags & bit != 0
}

impl Page {
    pub fn install_input(self: &Rc<Self>) {
        let mut tags = self.tags.get();
        let release = Rc::downgrade(self);
        tags.release_key = on(move |_| {
            if let Some(page) = release.upgrade() {
                page.release_held_keys();
            }
        });
        self.tags.set(tags);
        let window = abi::window();
        let document = abi::document();
        let canvas = self.canvas;
        let mut registered = Vec::new();
        for name in WINDOW_EVENTS {
            registered.push(self.listen(window, name, LISTEN_CAPTURE | LISTEN_ACTIVE, Self::on_key));
        }
        registered.push(self.listen(window, "blur", 0, |page, _| page.release_all()));
        registered.push(self.listen(canvas, "pointerdown", LISTEN_ACTIVE, Self::on_pointer_down));
        registered.push(self.listen(canvas, "pointermove", 0, Self::on_pointer_move));
        registered.push(self.listen(canvas, "pointerup", 0, Self::on_pointer_up));
        registered.push(self.listen(canvas, "pointercancel", 0, |page, _| page.release_all()));
        registered.push(self.listen(canvas, "wheel", LISTEN_ACTIVE, Self::on_wheel));
        registered.push(self.listen(canvas, "contextmenu", LISTEN_ACTIVE, |_, _| prevent_default()));
        registered.push(self.listen(document, "fullscreenchange", 0, |_, _| {
            abi::lock_keyboard(events::fullscreen_active());
        }));
        self.input.borrow_mut().listeners.extend(registered);
    }

    pub fn listen(
        self: &Rc<Self>,
        target: Handle,
        name: &str,
        flags: u32,
        handler: fn(&Rc<Self>, Event),
    ) -> Handle {
        let weak = Rc::downgrade(self);
        let tag = on(move |event| {
            if let Some(page) = weak.upgrade() {
                handler(&page, event);
            }
        });
        abi::listen(target, name, tag, flags)
    }

    fn release_all(&self) {
        if let Some(session) = self.session() {
            session.release_all();
        }
    }

    pub fn release_held_keys(&self) {
        let held = self.input.borrow_mut().keys.release();
        if let Some(session) = self.session() {
            for action in held {
                session.key(action.code, action.down);
            }
        }
    }

    fn on_key(self: &Rc<Self>, event: Event) {
        let events::KeyEvent { flags, code: code_text } = events::key_event(event.value(), self.canvas);
        let Some(session) = self.session() else { return };
        let Some(code) = dom_code_to_linux(&code_text) else { return };
        if flag(flags, KEY_UP) {
            self.key_up(&session, code);
            return;
        }
        if !flag(flags, KEY_FOCUSED) || !session.keyboard_open() || code_text == BROWSER_FULLSCREEN_KEY {
            return;
        }
        let modifiers = Modifiers::from_flags(flags);
        let repeat = flag(flags, KEY_REPEAT);
        let pasting = is_paste_chord(&code_text, modifiers) && !repeat && !self.input.borrow().keys.holding();
        if pasting {
            self.input.borrow_mut().keys.hold(KeyAction { code, down: true });
            abi::schedule(PASTE_EVENT_WAIT_MS, self.tags.get().release_key, NO_TOKEN);
            return;
        }
        prevent_default();
        if !repeat {
            self.apply_key(&session, KeyAction { code, down: true });
        }
    }

    fn key_up(&self, session: &crate::session::Session, code: u32) {
        let holding = self.input.borrow().keys.holding();
        if holding {
            self.apply_key(session, KeyAction { code, down: false });
            prevent_default();
        } else if session.key(code, false) {
            prevent_default();
        }
    }

    fn apply_key(&self, session: &crate::session::Session, action: KeyAction) {
        let immediate = self.input.borrow_mut().keys.apply(action);
        if let Some(action) = immediate {
            session.key(action.code, action.down);
        }
    }

    fn aim_and_sync(session: &crate::session::Session, pointer: &PointerEvent, aimed: bool) {
        if aimed {
            let (x, y) = aim(pointer.x, pointer.y, pointer.rect, pointer.canvas);
            session.move_to(x, y);
        }
        for (bit, code) in POINTER_BUTTONS {
            session.tablet_button(code, pointer.buttons & bit != 0);
        }
    }

    fn on_pointer_down(self: &Rc<Self>, event: Event) {
        let pointer = events::pointer_event(event.value());
        prevent_default();
        abi::focus(self.canvas);
        abi::capture_pointer(self.canvas, pointer.id);
        if let Some(session) = self.session() {
            Self::aim_and_sync(&session, &pointer, true);
        }
    }

    fn on_pointer_move(self: &Rc<Self>, event: Event) {
        let pointer = events::pointer_event(event.value());
        if let Some(session) = self.session() {
            Self::aim_and_sync(&session, &pointer, true);
        }
    }

    fn on_pointer_up(self: &Rc<Self>, event: Event) {
        let pointer = events::pointer_event(event.value());
        if let Some(session) = self.session() {
            Self::aim_and_sync(&session, &pointer, false);
        }
    }

    fn on_wheel(self: &Rc<Self>, event: Event) {
        let (delta, mode) = events::wheel_event(event.value());
        let Some(session) = self.session().filter(|session| session.tablet_open()) else { return };
        prevent_default();
        let clicks = if mode == DOM_DELTA_PIXEL {
            self.input.borrow_mut().wheel.pixel_clicks(delta)
        } else {
            line_clicks(delta)
        };
        if clicks != 0 || mode != DOM_DELTA_PIXEL {
            session.tablet_wheel(clicks);
        }
    }

    pub fn update_input(&self, keyboard: bool, tablet: bool) {
        abi::toggle_class(self.canvas, HIDDEN_POINTER_CLASS, tablet);
        if keyboard && abi::body_is_active() {
            abi::focus(self.canvas);
        }
    }

    pub fn dispose_input(&self) {
        self.release_all();
        for listener in std::mem::take(&mut self.input.borrow_mut().listeners) {
            abi::unlisten(listener);
        }
        abi::toggle_class(self.canvas, HIDDEN_POINTER_CLASS, false);
    }
}
