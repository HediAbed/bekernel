use host_core::Handle;

use crate::abi::raw;
use crate::js::{self, Arg, Js, Value};

const ARRAY_BUFFER: &str = "ArrayBuffer";
const SHARED_ARRAY_BUFFER: &str = "SharedArrayBuffer";
const FILL: &str = "fill";
const ZEROED: u32 = 0;

pub(crate) fn trap(error: &Value) -> ! {
    let text = error.text();
    let _ = js::global("console").call("error", &[Arg::Text(&format!("[host] {text}"))]);
    std::process::abort()
}

pub(crate) fn must<T>(outcome: Result<T, Value>) -> T {
    outcome.unwrap_or_else(|error| trap(&error))
}

fn address_of(bytes: &[u8]) -> usize {
    bytes.as_ptr().addr()
}

#[must_use]
pub fn length_of(buffer: Handle) -> u64 {
    js::byte_length(buffer)
}

pub fn copy_between(
    target: Handle,
    target_offset: usize,
    source: Handle,
    source_offset: usize,
    length: usize,
) {
    must(js::copy_bytes(target, target_offset, source, source_offset, length));
}

pub fn copy_from_memory(target: Handle, target_offset: usize, memory: Handle, bytes: &[u8]) {
    copy_between(target, target_offset, memory, address_of(bytes), bytes.len());
}

pub fn copy_to_memory(memory: Handle, bytes: &mut [u8], source: Handle, source_offset: usize) {
    copy_between(memory, bytes.as_mut_ptr().addr(), source, source_offset, bytes.len());
}

#[must_use]
pub fn new_buffer(length: usize) -> Handle {
    must(js::construct_global(ARRAY_BUFFER, &[Arg::from(length)])).into_handle()
}

#[must_use]
pub fn new_shared_buffer(length: usize) -> Handle {
    must(js::construct_global(SHARED_ARRAY_BUFFER, &[Arg::from(length)])).into_handle()
}

pub fn zero_fill(buffer: Handle, offset: usize, length: usize) {
    let view = must(js::view_of(buffer, offset, length));
    must(view.call(FILL, &[Arg::from(ZEROED)]));
}

#[must_use]
pub fn live_handles() -> u32 {
    raw::js_live()
}

pub fn release(handle: Handle) {
    js::release(handle);
}
