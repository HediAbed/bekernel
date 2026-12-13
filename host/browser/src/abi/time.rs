use std::cell::Cell;

use crate::abi::buffers::must;
use crate::abi::raw;
use crate::js::{self, Arg, Js};

const CRYPTO: &str = "crypto";
const GET_RANDOM_VALUES: &str = "getRandomValues";
const NO_CLOCK_OFFSET: f64 = 0.0;

thread_local! {
    static CLOCK_OFFSET: Cell<f64> = const { Cell::new(NO_CLOCK_OFFSET) };
}

pub fn set_clock_offset(milliseconds: f64) {
    CLOCK_OFFSET.set(milliseconds);
}

#[must_use]
pub fn now() -> f64 {
    raw::wall()
}

#[must_use]
pub fn monotonic() -> f64 {
    raw::monotonic() + CLOCK_OFFSET.get()
}

pub fn fill_random(target: &mut [u8]) {
    let view = must(js::own_view(target.as_mut_ptr().addr(), target.len()));
    must(js::global(CRYPTO).call(GET_RANDOM_VALUES, &[Arg::from(&view)]));
}

#[must_use]
pub fn start_timer(milliseconds: f64, tag: u32, token: u32) -> u32 {
    exact(raw::js_set_timeout(tag, token, milliseconds))
}

pub fn schedule(milliseconds: f64, tag: u32, token: u32) {
    let _ = start_timer(milliseconds, tag, token);
}

pub fn clear_timer(timer: u32) {
    raw::js_clear_timeout(f64::from(timer));
}

fn exact(number: f64) -> u32 {
    device_kit::number::exact_u32(number).unwrap_or_default()
}
