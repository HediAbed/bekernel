use super::emit_util::{LT, LU, get};
use super::kind::V;
use crate::emit::Emit;
use crate::simd::{I64X2_EXTRACT_LANE, I64X2_REPLACE_LANE, I64X2_SPLAT};
use crate::slots;
use crate::wasm::{I64_AND, I64_MUL, I64_OR, I64_SHL, I64_SHR_U, I64_XOR};

const NO_SECOND: u32 = 0xffff_ffff;
const LOW_WORD_MASK: u64 = 0xffff_ffff;
const WORD_SHIFT: u64 = 32;
const SPREAD_MASK: u64 = 0x1111_1111;
const FULL_SPREAD_MASK: u64 = 0x1111_1111_1111_1111;
const STRIDE: u32 = 4;
const SIDES: u32 = 2;
const FIRST_PRODUCT: u32 = 4;
const SPLIT_SCRATCH: u32 = 4;
const LOW_PRODUCT: u32 = 4;
const HIGH_PRODUCT: u32 = 5;
const MIDDLE: u32 = 6;
const HIGH_LANE: u8 = 1;
const PAIR_STRIDE: u32 = 2;
const A0: u32 = LU;
const A1: u32 = LU + 1;
const B0: u32 = LU + 2;
const B1: u32 = LU + 3;

fn spread(e: &mut Emit<'_>, first: u32, second: u32, side: u32, i: u32) {
    e.get(first);
    if second != NO_SECOND {
        e.get(second);
        e.op(I64_XOR);
    }
    e.k64(SPREAD_MASK << i);
    e.op(I64_AND);
    e.set(LT + STRIDE * side + i);
}

fn clmul32(e: &mut Emit<'_>, (xa, xb): (u32, u32), (ya, yb): (u32, u32)) {
    let mut side: u32 = 0;
    while side < SIDES {
        let mut i: u32 = 0;
        while i < STRIDE {
            if side == 0 {
                spread(e, xa, xb, side, i);
            } else {
                spread(e, ya, yb, side, i);
            }
            i += 1;
        }
        side += 1;
    }
    let mut k: u32 = 0;
    while k < STRIDE {
        let mut i: u32 = 0;
        while i < STRIDE {
            e.get(LT + i);
            e.get(LT + FIRST_PRODUCT + (k + STRIDE - i) % STRIDE);
            e.op(I64_MUL);
            if i > 0 {
                e.op(I64_XOR);
            }
            i += 1;
        }
        e.k64(FULL_SPREAD_MASK << k);
        e.op(I64_AND);
        if k > 0 {
            e.op(I64_OR);
        }
        k += 1;
    }
}

fn split(e: &mut Emit<'_>, v: &V, side: u32) {
    get(e, if side == 0 { v.n } else { v.m });
    e.vlane(I64X2_EXTRACT_LANE, v.x);
    e.set(LU + SPLIT_SCRATCH);
    e.get(LU + SPLIT_SCRATCH);
    e.k64(LOW_WORD_MASK);
    e.op(I64_AND);
    e.set(LU + PAIR_STRIDE * side);
    e.get(LU + SPLIT_SCRATCH);
    e.k64(WORD_SHIFT);
    e.op(I64_SHR_U);
    e.set(LU + PAIR_STRIDE * side + 1);
}

pub fn pmull(e: &mut Emit<'_>, v: &V) {
    split(e, v, 0);
    split(e, v, 1);
    clmul32(e, (A0, NO_SECOND), (B0, NO_SECOND));
    e.set(LU + LOW_PRODUCT);
    clmul32(e, (A1, NO_SECOND), (B1, NO_SECOND));
    e.set(LU + HIGH_PRODUCT);
    clmul32(e, (A0, A1), (B0, B1));
    e.get(LU + LOW_PRODUCT);
    e.op(I64_XOR);
    e.get(LU + HIGH_PRODUCT);
    e.op(I64_XOR);
    e.set(LU + MIDDLE);
    e.get(LU + LOW_PRODUCT);
    e.get(LU + MIDDLE);
    e.k64(WORD_SHIFT);
    e.op(I64_SHL);
    e.op(I64_XOR);
    e.vop(I64X2_SPLAT);
    e.get(LU + HIGH_PRODUCT);
    e.get(LU + MIDDLE);
    e.k64(WORD_SHIFT);
    e.op(I64_SHR_U);
    e.op(I64_XOR);
    e.vlane(I64X2_REPLACE_LANE, HIGH_LANE);
    slots::set_v(e, v.d);
}
