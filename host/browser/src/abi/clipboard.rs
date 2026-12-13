use host_core::Handle;

use crate::abi::buffers::must;
use crate::js::{self, Arg, Js};
use crate::reactor::{self, Event};

const NAVIGATOR: &str = "navigator";
const IS_SECURE_CONTEXT: &str = "isSecureContext";
const CLIPBOARD: &str = "clipboard";
const READ_TEXT: &str = "readText";
const WRITE_TEXT: &str = "writeText";
const PERMISSIONS: &str = "permissions";
const QUERY: &str = "query";
const NAME: &str = "name";
const CLIPBOARD_READ: &str = "clipboard-read";
const STATE: &str = "state";
const TARGET: &str = "target";
const ADD_EVENT_LISTENER: &str = "addEventListener";
const CHANGE: &str = "change";
const STATES: [&str; 3] = ["granted", "denied", "prompt"];
const UNKNOWN_STATE: u32 = 0;

fn clipboard() -> js::Outcome {
    js::global(NAVIGATOR).get(CLIPBOARD)
}

#[must_use]
pub fn can_read_clipboard() -> bool {
    let secure = js::GLOBAL.get(IS_SECURE_CONTEXT).is_ok_and(|secure| secure.truthy());
    let reads = clipboard().is_ok_and(|clipboard| !clipboard.is_undefined() && clipboard.has(READ_TEXT));
    let permissions =
        js::global(NAVIGATOR).get(PERMISSIONS).is_ok_and(|permissions| !permissions.is_undefined());
    secure && reads && permissions
}

#[must_use]
pub fn can_write_clipboard() -> bool {
    clipboard().is_ok_and(|clipboard| !clipboard.is_undefined())
}

fn state_index(status: Handle) -> u32 {
    let state = status.get(STATE).map_or_default(|state| state.text());
    STATES
        .iter()
        .position(|known| *known == state)
        .and_then(|index| u32::try_from(index).ok())
        .unwrap_or(UNKNOWN_STATE)
}

pub fn watch_clipboard_permission(tag: u32) {
    let changed = reactor::on(move |event| {
        if let Ok(status) = event.value().get(TARGET) {
            reactor::dispatch(tag, &Event::new(false, state_index(status.handle()), js::UNDEFINED));
        }
    });
    let answered = reactor::once(move |event| {
        if event.failed {
            reactor::dispatch(tag, &Event::new(true, 0, js::UNDEFINED));
            return;
        }
        let status = event.value();
        reactor::dispatch(tag, &Event::new(false, state_index(status), js::UNDEFINED));
        let listener = js::callback(changed, false, 0);
        must(status.call(ADD_EVENT_LISTENER, &[Arg::from(CHANGE), Arg::from(&listener)]));
    });
    let descriptor = must(js::object());
    must(descriptor.set(NAME, CLIPBOARD_READ));
    let permissions = js::global(NAVIGATOR).get(PERMISSIONS);
    js::settle(
        permissions.and_then(|permissions| permissions.call(QUERY, &[Arg::from(&descriptor)])),
        answered,
    );
}

pub fn start_clipboard_read(tag: u32) {
    js::settle(clipboard().and_then(|clipboard| clipboard.call(READ_TEXT, &[])), tag);
}

pub fn start_clipboard_write(text: &str, tag: u32) {
    js::settle(clipboard().and_then(|clipboard| clipboard.call(WRITE_TEXT, &[Arg::from(text)])), tag);
}
