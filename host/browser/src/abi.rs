#![allow(unsafe_code)]

use host_core::bridge::Slot;

mod atomics;
mod audio;
mod bridge;
mod buffers;
mod callbacks;
mod clipboard;
mod dom;
mod errors;
mod fetches;
mod files;
mod http;
mod jit;
mod kernel;
mod linking;
mod listeners;
mod page;
mod sockets;
mod time;
mod workers;

pub use crate::stacks::{
    attach_stacks, close_stacks, new_promise, resolve_promise, stack_activity, start_stacks,
    start_stacks_with,
};
pub use atomics::*;
pub use audio::*;
pub use bridge::attach_bridge;
pub(crate) use buffers::must;
pub use buffers::*;
pub use callbacks::*;
pub use clipboard::*;
pub use dom::*;
pub use errors::*;
pub use fetches::*;
pub use files::*;
pub use http::*;
pub use jit::*;
pub use kernel::*;
pub use linking::*;
pub use listeners::*;
pub use page::*;
pub use sockets::*;
pub use time::*;
pub use workers::*;

pub(crate) mod raw {
    #[link(wasm_import_module = "clock")]
    unsafe extern "C" {
        pub(crate) safe fn monotonic() -> f64;
        pub(crate) safe fn wall() -> f64;
    }

    #[link(wasm_import_module = "loader")]
    unsafe extern "C" {
        pub(crate) safe fn js_release(handle: u32);
        pub(crate) safe fn js_dup(handle: u32) -> u32;
        pub(crate) safe fn js_set_handler(index: u32);
        pub(crate) safe fn js_set_timeout(tag: u32, extra: u32, milliseconds: f64) -> f64;
        pub(crate) safe fn js_clear_timeout(timer: f64);
        pub(crate) safe fn js_wait_async(
            buffer: u32,
            word: u32,
            expected: i32,
            timeout: f64,
            tag: u32,
            extra: u32,
        );
        pub(crate) safe fn js_file_read(file: u32, buffer: u32, offset: u32, length: u32, at: f64) -> f64;
        pub(crate) safe fn js_file_write(file: u32, buffer: u32, offset: u32, length: u32, at: f64) -> f64;
        pub(crate) safe fn js_callback(tag: u32, failed: u32, extra: u32) -> u32;
        pub(crate) safe fn js_string(pointer: u32, length: u32) -> u32;
        pub(crate) safe fn js_number(value: f64) -> u32;
        pub(crate) safe fn js_bigint(value: i64) -> u32;
        pub(crate) safe fn js_f64(handle: u32) -> f64;
        pub(crate) safe fn js_truthy(handle: u32) -> u32;
        pub(crate) safe fn js_same(first: u32, second: u32) -> u32;
        pub(crate) safe fn js_is_undefined(handle: u32) -> u32;
        pub(crate) safe fn js_get(object: u32, key: u32) -> i32;
        pub(crate) safe fn js_set(object: u32, key: u32, value: u32) -> i32;
        pub(crate) safe fn js_has(object: u32, key: u32) -> i32;
        pub(crate) safe fn js_apply(function: u32, this: u32, arguments: u32) -> i32;
        pub(crate) safe fn js_copy(
            target: u32,
            target_offset: u32,
            source: u32,
            source_offset: u32,
            length: u32,
        ) -> i32;
        pub(crate) safe fn js_construct(constructor: u32, arguments: u32) -> i32;
        pub(crate) safe fn js_array0() -> u32;
        pub(crate) safe fn js_array1(a: u32) -> u32;
        pub(crate) safe fn js_array2(a: u32, b: u32) -> u32;
        pub(crate) safe fn js_array3(a: u32, b: u32, c: u32) -> u32;
        pub(crate) safe fn js_array4(a: u32, b: u32, c: u32, d: u32) -> u32;
        pub(crate) safe fn js_array5(a: u32, b: u32, c: u32, d: u32, e: u32) -> u32;
        pub(crate) safe fn js_array6(a: u32, b: u32, c: u32, d: u32, e: u32, f: u32) -> u32;
        pub(crate) safe fn js_live() -> u32;
        pub(crate) safe fn js_half_load(buffer: u32, index: u32) -> i32;
        pub(crate) safe fn js_half_store(buffer: u32, index: u32, value: i32);
        pub(crate) safe fn js_atomic_load(view: u32, index: u32) -> i32;
        pub(crate) safe fn js_atomic_store(view: u32, index: u32, value: i32);
        pub(crate) safe fn js_atomic_add(view: u32, index: u32, value: i32);
        pub(crate) safe fn js_atomic_or(view: u32, index: u32, value: i32);
        pub(crate) safe fn js_atomic_and(view: u32, index: u32, value: i32);
        pub(crate) safe fn js_atomic_exchange(view: u32, index: u32, value: i32) -> i32;
        pub(crate) safe fn js_atomic_compare_exchange(
            view: u32,
            index: u32,
            expected: i32,
            replacement: i32,
        ) -> i32;
        pub(crate) safe fn js_atomic_notify(view: u32, index: u32);
        pub(crate) safe fn js_atomic_wait(view: u32, index: u32, expected: i32, timeout: f64);
        pub(crate) safe fn js_i64(handle: u32) -> i64;
        pub(crate) safe fn js_set_suspenders(
            poll_oneoff: u32,
            proc_exit: u32,
            switch_to: u32,
            sched_yield: u32,
        );
        pub(crate) safe fn js_set_unsupported(index: u32);
    }
}

fn narrow(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn address_of(bytes: &[u8]) -> u32 {
    narrow(bytes.as_ptr().addr())
}

fn address_of_mut(bytes: &mut [u8]) -> u32 {
    narrow(bytes.as_mut_ptr().addr())
}

type Copy = unsafe extern "C" fn(u32, u32, u32);
type Update = unsafe extern "C" fn(u32, i32);
type Read = unsafe extern "C" fn(u32) -> i32;
type Signal = unsafe extern "C" fn(u32);
type Exchange = unsafe extern "C" fn(u32, i32, i32) -> i32;
type Wait = unsafe extern "C" fn(u32, i32, u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bridge {
    first: usize,
}

impl Bridge {
    fn at(self, slot: Slot) -> usize {
        self.first + slot.index() as usize
    }

    pub fn guest_to_own(self, guest: usize, target: &mut [u8]) {
        let call = unsafe { std::mem::transmute::<usize, Copy>(self.at(Slot::GuestToOwn)) };
        unsafe { call(narrow(guest), address_of_mut(target), narrow(target.len())) };
    }

    pub fn own_to_guest(self, guest: usize, bytes: &[u8]) {
        let call = unsafe { std::mem::transmute::<usize, Copy>(self.at(Slot::OwnToGuest)) };
        unsafe { call(address_of(bytes), narrow(guest), narrow(bytes.len())) };
    }

    pub fn guest_to_ring(self, ring: usize, guest: usize, length: usize) {
        let call = unsafe { std::mem::transmute::<usize, Copy>(self.at(Slot::GuestToRing)) };
        unsafe { call(narrow(ring), narrow(guest), narrow(length)) };
    }

    #[must_use]
    pub fn ring_load(self, address: usize) -> i32 {
        let call = unsafe { std::mem::transmute::<usize, Read>(self.at(Slot::RingLoad)) };
        unsafe { call(narrow(address)) }
    }

    pub fn ring_store(self, address: usize, value: i32) {
        let call = unsafe { std::mem::transmute::<usize, Update>(self.at(Slot::RingStore)) };
        unsafe { call(narrow(address), value) };
    }

    pub fn ring_add(self, address: usize, amount: i32) {
        let call = unsafe { std::mem::transmute::<usize, Update>(self.at(Slot::RingAdd)) };
        unsafe { call(narrow(address), amount) };
    }

    #[must_use]
    pub fn ring_compare_exchange(self, address: usize, expected: i32, replacement: i32) -> i32 {
        let call = unsafe { std::mem::transmute::<usize, Exchange>(self.at(Slot::RingCompareExchange)) };
        unsafe { call(narrow(address), expected, replacement) }
    }

    pub fn ring_notify(self, address: usize) {
        let call = unsafe { std::mem::transmute::<usize, Signal>(self.at(Slot::RingNotify)) };
        unsafe { call(narrow(address)) };
    }

    pub fn ring_wait(self, address: usize, expected: i32, timeout_ms: u32) {
        let call = unsafe { std::mem::transmute::<usize, Wait>(self.at(Slot::RingWait)) };
        unsafe { call(narrow(address), expected, timeout_ms) };
    }

    pub fn guest_raise(self, address: usize, bits: u32) {
        let call = unsafe { std::mem::transmute::<usize, Update>(self.at(Slot::GuestRaise)) };
        unsafe { call(narrow(address), bits.cast_signed()) };
    }
}
