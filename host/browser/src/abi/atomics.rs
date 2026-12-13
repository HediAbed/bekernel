use host_core::Handle;

use crate::abi::raw;
use crate::js::{self, Js};

const WAIT_ASYNC: &str = "waitAsync";
const HALF_WORD_BYTES: usize = 2;
const ATOMICS: &str = "Atomics";

fn index(word: usize) -> u32 {
    u32::try_from(word).unwrap_or(u32::MAX)
}

#[must_use]
pub fn load(buffer: Handle, word: usize) -> i32 {
    raw::js_atomic_load(buffer.raw(), index(word))
}

pub fn store(buffer: Handle, word: usize, value: i32) {
    raw::js_atomic_store(buffer.raw(), index(word), value);
}

pub fn add(buffer: Handle, word: usize, value: i32) {
    raw::js_atomic_add(buffer.raw(), index(word), value);
}

pub fn or_bits(buffer: Handle, word: usize, bits: i32) {
    raw::js_atomic_or(buffer.raw(), index(word), bits);
}

pub fn and_bits(buffer: Handle, word: usize, bits: i32) {
    raw::js_atomic_and(buffer.raw(), index(word), bits);
}

#[must_use]
pub fn exchange(buffer: Handle, word: usize, value: i32) -> i32 {
    raw::js_atomic_exchange(buffer.raw(), index(word), value)
}

#[must_use]
pub fn exchange_word(buffer: Handle, word: usize, expected: i32, replacement: i32) -> i32 {
    raw::js_atomic_compare_exchange(buffer.raw(), index(word), expected, replacement)
}

pub fn notify_word(buffer: Handle, word: usize) {
    raw::js_atomic_notify(buffer.raw(), index(word));
}

pub fn wait_word(buffer: Handle, word: usize, expected: i32, timeout_ms: f64) {
    raw::js_atomic_wait(buffer.raw(), index(word), expected, timeout_ms);
}

#[must_use]
pub fn load_half(buffer: Handle, offset: usize) -> u16 {
    let value = raw::js_half_load(buffer.raw(), index(offset / HALF_WORD_BYTES));
    u16::try_from(value).unwrap_or_default()
}

pub fn store_half(buffer: Handle, offset: usize, value: u16) {
    raw::js_half_store(buffer.raw(), index(offset / HALF_WORD_BYTES), i32::from(value));
}

#[must_use]
pub fn has_wait_async() -> bool {
    js::global(ATOMICS).has(WAIT_ASYNC)
}

pub fn wait_word_async(buffer: Handle, word: usize, expected: i32, timeout_ms: f64, tag: u32, token: u32) {
    raw::js_wait_async(buffer.raw(), index(word), expected, timeout_ms, tag, token);
}
