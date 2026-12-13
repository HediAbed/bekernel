use host_browser::Handle;
use host_browser::js::{self, Arg, Js};
use host_core::{Pixels, Rect};

const CTRL_KEY: &str = "ctrlKey";
const ALT_KEY: &str = "altKey";
const META_KEY: &str = "metaKey";
const SHIFT_KEY: &str = "shiftKey";
const REPEAT: &str = "repeat";
const TYPE: &str = "type";
const KEY_UP_EVENT: &str = "keyup";
const CODE: &str = "code";
const DOCUMENT: &str = "document";
const ACTIVE_ELEMENT: &str = "activeElement";
const CLIENT_X: &str = "clientX";
const CLIENT_Y: &str = "clientY";
const BUTTONS: &str = "buttons";
const POINTER_ID: &str = "pointerId";
const CURRENT_TARGET: &str = "currentTarget";
const GET_BOUNDING_CLIENT_RECT: &str = "getBoundingClientRect";
const LEFT: &str = "left";
const TOP: &str = "top";
const WIDTH: &str = "width";
const HEIGHT: &str = "height";
const DELTA_Y: &str = "deltaY";
const DELTA_MODE: &str = "deltaMode";
const CLIPBOARD_DATA: &str = "clipboardData";
const GET_DATA: &str = "getData";
const PLAIN_TEXT: &str = "text/plain";
const FULLSCREEN_ELEMENT: &str = "fullscreenElement";
const VISIBILITY_STATE: &str = "visibilityState";
const HIDDEN: &str = "hidden";

pub const KEY_CTRL: u32 = 1;
pub const KEY_ALT: u32 = 2;
pub const KEY_META: u32 = 4;
pub const KEY_SHIFT: u32 = 8;
pub const KEY_REPEAT: u32 = 16;
pub const KEY_UP: u32 = 32;
pub const KEY_FOCUSED: u32 = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyEvent {
    pub flags: u32,
    pub code: String,
}

#[derive(Debug, Clone, Copy)]
pub struct PointerEvent {
    pub x: f64,
    pub y: f64,
    pub buttons: u32,
    pub id: u32,
    pub rect: Rect,
    pub canvas: Pixels,
}

fn number(object: Handle, name: &'static str) -> f64 {
    object.get(name).map_or(0.0, |value| value.number())
}

fn whole(value: f64) -> u32 {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let whole = value as u32;
    whole
}

fn flag(event: Handle, name: &'static str, bit: u32) -> u32 {
    if event.get(name).is_ok_and(|value| value.truthy()) { bit } else { 0 }
}

#[must_use]
pub fn key_event(event: Handle, canvas: Handle) -> KeyEvent {
    let released = event.get(TYPE).is_ok_and(|kind| kind.text() == KEY_UP_EVENT);
    let focused = js::global(DOCUMENT).get(ACTIVE_ELEMENT).is_ok_and(|active| active.is(canvas));
    let flags = flag(event, CTRL_KEY, KEY_CTRL)
        | flag(event, ALT_KEY, KEY_ALT)
        | flag(event, META_KEY, KEY_META)
        | flag(event, SHIFT_KEY, KEY_SHIFT)
        | flag(event, REPEAT, KEY_REPEAT)
        | if released { KEY_UP } else { 0 }
        | if focused { KEY_FOCUSED } else { 0 };
    KeyEvent { flags, code: event.get(CODE).map_or_default(|code| code.text()) }
}

const NO_RECT: Rect = Rect { left: 0.0, top: 0.0, width: 0.0, height: 0.0 };
const NO_PIXELS: Pixels = Pixels { width: 0.0, height: 0.0 };

fn rect_of(bounds: Handle) -> Rect {
    Rect {
        left: number(bounds, LEFT),
        top: number(bounds, TOP),
        width: number(bounds, WIDTH),
        height: number(bounds, HEIGHT),
    }
}

#[must_use]
pub fn pointer_event(event: Handle) -> PointerEvent {
    let target = event.get(CURRENT_TARGET).ok();
    let bounds = target.as_ref().and_then(|target| target.call(GET_BOUNDING_CLIENT_RECT, &[]).ok());
    let canvas = target.as_ref().map_or(NO_PIXELS, |target| Pixels {
        width: number(target.handle(), WIDTH),
        height: number(target.handle(), HEIGHT),
    });
    PointerEvent {
        x: number(event, CLIENT_X),
        y: number(event, CLIENT_Y),
        buttons: whole(number(event, BUTTONS)),
        id: whole(number(event, POINTER_ID)),
        rect: bounds.map_or(NO_RECT, |bounds| rect_of(bounds.handle())),
        canvas,
    }
}

#[must_use]
pub fn wheel_event(event: Handle) -> (f64, f64) {
    (number(event, DELTA_Y), number(event, DELTA_MODE))
}

#[must_use]
pub fn pasted_text(event: Handle) -> String {
    let data = event.get(CLIPBOARD_DATA).ok().filter(|data| !data.is_undefined());
    let text = data.and_then(|data| data.call(GET_DATA, &[Arg::from(PLAIN_TEXT)]).ok());
    text.map_or_default(|text| text.text())
}

#[must_use]
pub fn fullscreen_active() -> bool {
    js::global(DOCUMENT).get(FULLSCREEN_ELEMENT).is_ok_and(|element| !element.is_undefined())
}

#[must_use]
pub fn page_hidden() -> bool {
    js::global(DOCUMENT).get(VISIBILITY_STATE).is_ok_and(|state| state.text() == HIDDEN)
}
