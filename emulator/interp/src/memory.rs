#![expect(clippy::inline_always)]

use kwemu_mmu::Scalar;

use crate::guest::{Guest, STORE_FAULT, STORE_HIT_CODE, STORE_LANES, STORE_OK, StoreValues};
use crate::pass::{Cx, Next};

pub const PAIR_LANES: usize = 2;
pub const QUAD_PAIR_LANES: usize = STORE_LANES;
const PAIR: u64 = PAIR_LANES as u64;
const THIRD_LANE: usize = 2;
const FOURTH_LANE: usize = 3;

#[derive(Clone, Copy, Debug)]
pub struct Pair {
    pub first: u64,
    pub second: u64,
}

#[inline(always)]
pub fn load<T: Scalar, G: Guest>(cx: &mut Cx<'_, G>, va: u64) -> Option<u64> {
    let bytes = T::BYTES as u64;
    if let Some(host) = cx.cpu.front.read_hit_bytes(va, bytes) {
        return Some(cx.guest.read::<T>(host).widen());
    }
    let value = cx.guest.load_slow(cx.cpu, va, bytes);
    if cx.cpu.tail.a64.fault != 0 {
        cx.cpu.tail.a64.fault = 0;
        return None;
    }
    Some(value)
}

#[inline(always)]
pub fn store<T: Scalar, G: Guest>(cx: &mut Cx<'_, G>, va: u64, value: u64) -> u32 {
    let bytes = T::BYTES as u64;
    if let Some(host) = cx.cpu.front.write_hit_bytes(va, bytes) {
        cx.guest.write::<T>(host, T::narrow(value));
        return STORE_OK;
    }
    cx.guest.store_slow(cx.cpu, va, bytes, value)
}

#[inline(always)]
pub fn load_pair<T: Scalar, G: Guest>(cx: &mut Cx<'_, G>, va: u64) -> Option<Pair> {
    let bytes = T::BYTES as u64;
    if let Some(host) = cx.cpu.front.read_hit_bytes(va, PAIR * bytes) {
        let first = cx.guest.read::<T>(host).widen();
        let second = cx.guest.read::<T>(host.wrapping_add(bytes)).widen();
        return Some(Pair { first, second });
    }
    let first = load::<T, G>(cx, va)?;
    let second = load::<T, G>(cx, va.wrapping_add(bytes))?;
    Some(Pair { first, second })
}

#[inline(always)]
pub fn store_many<T: Scalar, G: Guest, const N: usize>(cx: &mut Cx<'_, G>, va: u64, values: [u64; N]) -> u32 {
    let bytes = T::BYTES as u64;
    if let Some(host) = cx.cpu.front.write_hit_bytes(va, N as u64 * bytes) {
        let mut index = 0;
        while index < N {
            cx.guest.write::<T>(host.wrapping_add(index as u64 * bytes), T::narrow(values[index]));
            index += 1;
        }
        return STORE_OK;
    }
    let lane = |index: usize| if index < N { values[index] } else { 0 };
    if N == PAIR_LANES {
        store_pair_slow(cx, va, bytes, lane(0), lane(1))
    } else {
        store_quad_slow(cx, va, bytes, (lane(0), lane(1)), (lane(THIRD_LANE), lane(FOURTH_LANE)))
    }
}

#[inline(never)]
fn store_pair_slow<G: Guest>(cx: &mut Cx<'_, G>, va: u64, bytes: u64, first: u64, second: u64) -> u32 {
    let padded: StoreValues = [first, second, 0, 0];
    cx.guest.store_n_slow(cx.cpu, va, bytes, padded, PAIR)
}

#[inline(never)]
fn store_quad_slow<G: Guest>(
    cx: &mut Cx<'_, G>,
    va: u64,
    bytes: u64,
    low: (u64, u64),
    high: (u64, u64),
) -> u32 {
    let padded: StoreValues = [low.0, low.1, high.0, high.1];
    cx.guest.store_n_slow(cx.cpu, va, bytes, padded, QUAD_PAIR_LANES as u64)
}

#[inline(always)]
#[must_use]
pub const fn stored(status: u32) -> Next {
    match status {
        STORE_OK => Next::Cont,
        STORE_HIT_CODE => Next::Stop,
        _ => Next::Fault,
    }
}

#[inline(always)]
#[must_use]
pub const fn faulted(status: u32) -> bool {
    status == STORE_FAULT
}
