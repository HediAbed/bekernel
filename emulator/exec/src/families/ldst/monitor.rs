use kwemu_state::NO_RESERVATION;

use crate::context::Context;
use crate::memory::Memory;

pub fn open<M: Memory>(cx: &mut Context<'_, M>, address: u64, bytes: u32, first: u64, second: u64) {
    cx.hart.reservation = address;
    cx.hart.reservation_value = first;
    cx.private.exclusive_size = bytes;
    cx.private.exclusive_second = second;
}

pub fn holds<M: Memory>(cx: &Context<'_, M>, address: u64, bytes: u32) -> bool {
    cx.hart.reservation == address && cx.private.exclusive_size == bytes
}

pub fn close<M: Memory>(cx: &mut Context<'_, M>) {
    cx.hart.reservation = NO_RESERVATION;
}
