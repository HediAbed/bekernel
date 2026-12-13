use kwemu_state::operand::replicate;

use super::kind::{LANE_BYTES, V};
use super::opcode::{ByLane, SHL, SHR_U};
use crate::emit::Emit;
use crate::locals::{L_Q, L_T, L_U, L_W, N_Q};
use crate::simd::{I8X16_SHUFFLE, V128_CONST, V128_OR};
use crate::slots;

pub const I32_ADD: u8 = 0x6a;
pub const I32_LOAD8_U: u8 = 0x2d;
pub const LQ: u32 = L_Q;
pub const LW: u32 = L_W;
pub const LU: u32 = L_U;
pub const LT: u32 = L_T;
pub const L_AES: u32 = L_Q + N_Q - 1;
pub const LQ1: u32 = L_Q + 1;
pub const LQ2: u32 = L_Q + 2;
pub const LQ3: u32 = L_Q + 3;
pub const LQ4: u32 = L_Q + 4;
pub const REGISTER_MASK: u8 = 31;
pub const BYTE_REPLICATE_BITS: u32 = 8;
const WORD_LANE_SIZE: usize = 2;
const DOUBLE_LANE_SIZE: usize = 3;
const WORD_BITS: u8 = 32;
const DOUBLE_BITS: u8 = 64;

pub fn k128(e: &mut Emit<'_>, lo: u64, hi: u64) {
    e.vop(V128_CONST);
    for byte in lo.to_le_bytes() {
        e.op(byte);
    }
    for byte in hi.to_le_bytes() {
        e.op(byte);
    }
}

pub fn k32x4(e: &mut Emit<'_>, x: u32) {
    let pair = (u64::from(x) << u32::BITS) | u64::from(x);
    k128(e, pair, pair);
}

pub fn k64x2(e: &mut Emit<'_>, x: u64) {
    k128(e, x, x);
}

pub fn shuffle(e: &mut Emit<'_>, idx: &[u8; LANE_BYTES]) {
    e.vop(I8X16_SHUFFLE);
    for byte in idx {
        e.op(*byte);
    }
}

pub fn get(e: &mut Emit<'_>, register: u8) {
    slots::get_v(e, register & REGISTER_MASK);
}

pub fn get_m(e: &mut Emit<'_>, v: &V) {
    get(e, v.m);
    if !v.bc {
        return;
    }
    get(e, v.m);
    shuffle(e, &v.bidx);
}

fn wide_shift(wide: bool, table: &ByLane) -> u32 {
    table[if wide { DOUBLE_LANE_SIZE } else { WORD_LANE_SIZE }]
}

pub fn ror(e: &mut Emit<'_>, local: u32, k: u8, wide: bool) {
    let width = if wide { DOUBLE_BITS } else { WORD_BITS };
    e.get(local);
    e.k32(i32::from(k));
    e.vop(wide_shift(wide, &SHR_U));
    e.get(local);
    e.k32(i32::from(width.wrapping_sub(k)));
    e.vop(wide_shift(wide, &SHL));
    e.vop(V128_OR);
}

pub fn shr_lanes(e: &mut Emit<'_>, local: u32, k: u8, wide: bool) {
    e.get(local);
    e.k32(i32::from(k));
    e.vop(wide_shift(wide, &SHR_U));
}

pub fn byte_lanes(value: u64) -> u64 {
    replicate(value, BYTE_REPLICATE_BITS)
}
