use std::cell::RefCell;

use device_kit::number::exact_u32;
use host_core::Handle;

use crate::abi::buffers::must;
use crate::js::{self, Arg, Js, Value};
use crate::reactor::Event;

const NAVIGATOR: &str = "navigator";
const HARDWARE_CONCURRENCY: &str = "hardwareConcurrency";
const LOCATION: &str = "location";
const RELOAD: &str = "reload";
const HREF: &str = "href";
const URL_CLASS: &str = "URL";
const INTL: &str = "Intl";
const NUMBER_FORMAT: &str = "NumberFormat";
const FORMAT: &str = "format";
const STYLE: &str = "style";
const UNIT_STYLE: &str = "unit";
const UNIT: &str = "unit";
const MEGABYTE: &str = "megabyte";
const MAXIMUM_FRACTION_DIGITS: &str = "maximumFractionDigits";
const WHOLE_MEGABYTES: u32 = 0;
const CONSOLE: &str = "console";
const KEYBOARD: &str = "keyboard";
const LOCK: &str = "lock";
const UNLOCK: &str = "unlock";
const LOCKS: &str = "locks";
const REQUEST: &str = "request";
const IF_AVAILABLE: &str = "ifAvailable";
const PROMISE: &str = "Promise";
const WITH_RESOLVERS: &str = "withResolvers";
const RESOLVE: &str = "resolve";
const PROMISE_MEMBER: &str = "promise";
const LOG: &str = "log";
const LEVELS: [&str; 3] = ["debug", "info", "error"];

thread_local! {
    static MEGABYTES: RefCell<Option<Handle>> = const { RefCell::new(None) };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleLevel {
    Debug,
    Info,
    Error,
}

#[must_use]
pub fn cores() -> u32 {
    js::global(NAVIGATOR)
        .get(HARDWARE_CONCURRENCY)
        .map_or(0, |cores| exact_u32(cores.number()).unwrap_or_default())
}

pub fn reload() {
    must(js::global(LOCATION).call(RELOAD, &[]));
}

#[must_use]
pub fn location() -> String {
    js::global(LOCATION).get(HREF).map_or_default(|href| href.text())
}

#[must_use]
pub fn resolve_url(relative: &str, base: &str) -> String {
    let resolved = js::construct_global(URL_CLASS, &[Arg::from(relative), Arg::from(base)]);
    resolved.and_then(|url| url.get(HREF)).map_or_default(|href| href.text())
}

pub(crate) fn resolve_loader_url(relative: &str) -> Result<String, Value> {
    let base = js::LOADER_URL.text();
    let url = js::construct_global(URL_CLASS, &[Arg::from(relative), Arg::from(base.as_str())])?;
    Ok(url.get(HREF)?.text())
}

fn megabyte_format() -> Handle {
    let cached = MEGABYTES.with_borrow(|format| *format);
    cached.unwrap_or_else(|| {
        let options = must(js::object());
        must(options.set(STYLE, UNIT_STYLE));
        must(options.set(UNIT, MEGABYTE));
        must(options.set(MAXIMUM_FRACTION_DIGITS, WHOLE_MEGABYTES));
        let format =
            must(js::construct_in(INTL, NUMBER_FORMAT, &[Arg::Nothing, Arg::from(&options)])).into_handle();
        MEGABYTES.with_borrow_mut(|cache| *cache = Some(format));
        format
    })
}

#[must_use]
pub fn megabytes_text(value: f64) -> String {
    megabyte_format().call(FORMAT, &[Arg::from(value)]).map_or_default(|text| text.text())
}

pub fn write_console(level: ConsoleLevel, text: &str) {
    must(js::global(CONSOLE).call(LEVELS[level as usize], &[Arg::from(text)]));
}

pub fn log_line(text: &str) {
    must(js::global(CONSOLE).call(LOG, &[Arg::from(text)]));
}

pub fn lock_keyboard(locked: bool) {
    let Ok(keyboard) = js::global(NAVIGATOR).get(KEYBOARD) else { return };
    if keyboard.is_undefined() {
        return;
    }
    if locked {
        if let Ok(locking) = keyboard.call(LOCK, &[]) {
            super::ignore_rejection(&locking);
        }
    } else {
        let _ = keyboard.call(UNLOCK, &[]);
    }
}

pub fn acquire_lock(name: &str, tag: u32) {
    let granted = crate::reactor::once(move |event| {
        if event.value().is_undefined() {
            crate::reactor::dispatch(tag, &Event::new(true, 0, js::UNDEFINED));
            return;
        }
        let resolvers = must(js::global(PROMISE).call(WITH_RESOLVERS, &[]));
        let release = must(resolvers.get(RESOLVE));
        crate::reactor::answer(must(resolvers.get(PROMISE_MEMBER)));
        crate::reactor::dispatch(tag, &Event::new(false, 0, release.handle()));
    });
    let options = must(js::object());
    must(options.set(IF_AVAILABLE, true));
    let callback = js::callback(granted, false, 0);
    must(js::global(NAVIGATOR).get(LOCKS).and_then(|locks| {
        locks.call(REQUEST, &[Arg::from(name), Arg::from(&options), Arg::from(&callback)])
    }));
}

pub fn release_lock(release: Handle) {
    let _ = js::apply(release, js::UNDEFINED, &[]);
    js::release(release);
}
