use host_core::Handle;

use crate::abi::buffers::must;
use crate::js::{self, Arg, Js};

const SLICE: &str = "slice";

fn invoke_with(callback: Handle, arguments: &[Arg<'_>]) -> js::Value {
    must(js::apply(callback, js::UNDEFINED, arguments))
}

pub fn invoke(callback: Handle, argument: u32) {
    invoke_with(callback, &[Arg::from(argument.cast_signed())]);
}

pub fn invoke_pair(callback: Handle, first: u32, second: u32) {
    invoke_with(callback, &[Arg::from(first.cast_signed()), Arg::from(second.cast_signed())]);
}

pub fn invoke_with_text(callback: Handle, argument: u32, text: &str) {
    invoke_with(callback, &[Arg::from(argument.cast_signed()), Arg::from(text)]);
}

pub fn invoke_record(callback: Handle, first: u32, second: u32, third: u32, text: &str) {
    let [first, second, third] = [first, second, third].map(u32::cast_signed);
    invoke_with(callback, &[Arg::from(first), Arg::from(second), Arg::from(third), Arg::from(text)]);
}

pub fn invoke_bytes(callback: Handle, source: Handle, offset: usize, length: usize) {
    let view = must(js::view_of(source, offset, length));
    let copy = must(view.call(SLICE, &[]));
    invoke_with(callback, &[Arg::from(&copy)]);
}

#[must_use]
pub fn query(callback: Handle, argument: u32) -> i32 {
    let answer = invoke_with(callback, &[Arg::from(argument.cast_signed())]);
    #[expect(clippy::cast_possible_truncation)]
    let truncated = answer.number() as i32;
    truncated
}
