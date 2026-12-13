use host_core::Handle;

use crate::abi::buffers::must;
use crate::js::{self, Arg, Js, Value};

const FETCH: &str = "fetch";
const HEADERS: &str = "headers";
const RANGE: &str = "range";
const CACHE: &str = "cache";
const GET: &str = "get";
const STATUS: &str = "status";
const BODY: &str = "body";
const CANCEL: &str = "cancel";
const GET_READER: &str = "getReader";
const READ: &str = "read";
const DONE: &str = "done";
const VALUE: &str = "value";
const SET: &str = "set";
const LENGTH: &str = "length";
const CATCH: &str = "catch";

pub fn start_fetch(url: &str, range: &str, cache: &str, tag: u32) {
    let headers = must(js::object());
    must(headers.set(RANGE, range));
    let init = must(js::object());
    must(init.set(HEADERS, &headers));
    must(init.set(CACHE, cache));
    js::settle(js::GLOBAL.call(FETCH, &[Arg::from(url), Arg::from(&init)]), tag);
}

#[must_use]
pub fn response_status(response: Handle) -> u32 {
    response.get(STATUS).map_or(0, |status| exact(status.number()))
}

fn exact(number: f64) -> u32 {
    device_kit::number::exact_u32(number).unwrap_or_default()
}

#[must_use]
pub fn header_of(response: Handle, name: &str) -> Option<String> {
    let headers = response.get(HEADERS).ok()?;
    let found = headers.call(GET, &[Arg::from(name)]).ok()?;
    (!found.is_undefined()).then(|| found.text())
}

pub fn cancel_body(response: Handle) {
    let Ok(body) = response.get(BODY) else { return };
    if body.is_undefined() {
        return;
    }
    if let Ok(cancelled) = body.call(CANCEL, &[]) {
        ignore_rejection(&cancelled);
    }
}

pub(crate) fn ignore_rejection(promise: &Value) {
    let _ = promise.call(CATCH, &[Arg::from(&crate::reactor::noop())]);
}

#[derive(Debug)]
pub struct BodyReader {
    reader: Value,
    target: Value,
    received: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chunk {
    pub received: usize,
    pub finished: bool,
}

impl BodyReader {
    pub fn open(response: Handle, buffer: Handle) -> Result<Self, Value> {
        let reader = response.get(BODY)?.call(GET_READER, &[])?;
        let target = js::view_of(buffer, 0, usize::try_from(js::byte_length(buffer)).unwrap_or_default())?;
        Ok(Self { reader, target, received: 0 })
    }

    pub fn request(&self, tag: u32) -> Result<(), Value> {
        js::then(self.reader.call(READ, &[])?.handle(), tag)
    }

    pub fn accept(&mut self, result: Handle) -> Result<Chunk, Value> {
        let finished = result.get(DONE)?.truthy();
        if !finished {
            let chunk = result.get(VALUE)?;
            self.target.call(SET, &[Arg::from(&chunk), Arg::from(self.received)])?;
            self.received += exact_length(chunk.get(LENGTH)?.number());
        }
        Ok(Chunk { received: self.received, finished })
    }

    pub fn abandon(&self) {
        if let Ok(cancelled) = self.reader.call(CANCEL, &[]) {
            ignore_rejection(&cancelled);
        }
    }
}

fn exact_length(number: f64) -> usize {
    device_kit::number::exact_u64(number).and_then(|count| usize::try_from(count).ok()).unwrap_or_default()
}
