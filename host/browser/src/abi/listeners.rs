use host_core::Handle;

use crate::abi::buffers::must;
use crate::js::{self, Arg, Js};

const ADD_EVENT_LISTENER: &str = "addEventListener";
const REMOVE_EVENT_LISTENER: &str = "removeEventListener";
const CAPTURE: &str = "capture";
const PASSIVE: &str = "passive";
const RESIZE_OBSERVER: &str = "ResizeObserver";
const OBSERVE: &str = "observe";
const DISCONNECT: &str = "disconnect";
const REQUEST_ANIMATION_FRAME: &str = "requestAnimationFrame";
const CANCEL_ANIMATION_FRAME: &str = "cancelAnimationFrame";
const SUBJECT_AT: usize = 0;
const TYPE_AT: usize = 1;
const LISTENER_AT: usize = 2;
const OPTIONS_AT: usize = 3;
pub const LISTEN_CAPTURE: u32 = 1;
pub const LISTEN_ACTIVE: u32 = 2;

#[must_use]
pub fn listen(target: Handle, name: &str, tag: u32, flags: u32) -> Handle {
    let options = must(js::object());
    must(options.set(CAPTURE, flags & LISTEN_CAPTURE != 0));
    must(options.set(PASSIVE, flags & LISTEN_ACTIVE == 0));
    let listener = js::callback(tag, false, 0);
    let kind = js::text(name);
    must(target.call(ADD_EVENT_LISTENER, &[Arg::from(&kind), Arg::from(&listener), Arg::from(&options)]));
    let record = js::array_of(&[target, kind.handle(), listener.handle(), options.handle()]);
    record.into_handle()
}

pub fn unlisten(registration: Handle) {
    let member = |index: usize| must(registration.get_at(index));
    let (subject, kind, listener, options) =
        (member(SUBJECT_AT), member(TYPE_AT), member(LISTENER_AT), member(OPTIONS_AT));
    must(subject.call(REMOVE_EVENT_LISTENER, &[Arg::from(&kind), Arg::from(&listener), Arg::from(&options)]));
    js::release(registration);
}

#[must_use]
pub fn observe_resize(target: Handle, tag: u32) -> Handle {
    let callback = js::callback(tag, false, 0);
    let observer = must(js::construct_global(RESIZE_OBSERVER, &[Arg::from(&callback)]));
    must(observer.call(OBSERVE, &[Arg::Handle(target)]));
    observer.into_handle()
}

pub fn release_resize_observer(observer: Handle) {
    must(observer.call(DISCONNECT, &[]));
    js::release(observer);
}

#[must_use]
pub fn request_frame(tag: u32) -> u32 {
    let callback = js::callback(tag, false, 0);
    let frame = must(js::GLOBAL.call(REQUEST_ANIMATION_FRAME, &[Arg::from(&callback)]));
    device_kit::number::exact_u32(frame.number()).unwrap_or_default()
}

pub fn cancel_frame(frame: u32) {
    must(js::GLOBAL.call(CANCEL_ANIMATION_FRAME, &[Arg::from(frame)]));
}
