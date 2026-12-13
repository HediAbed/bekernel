use super::common::pick;
use super::emit_util::{LQ, byte_lanes, get, get_m, k128, shuffle};
use super::kind::{LANE_BYTES, V};
use super::opcode::{ADD, SUB};
use super::select::{LONG_ADDSUB_LONG, LONG_MULL, SIZE_B, SIZE_D, SIZE_H, TBX_KEEP};
use crate::emit::Emit;
use crate::families::generic_fast::{general, low_half};
use crate::simd::{
    I8X16_EXTRACT_LANE_U, I8X16_LT_U, I8X16_SWIZZLE, I16X8_EXTRACT_LANE_U, I32X4_EXTRACT_LANE,
    V128_BITSELECT, V128_OR,
};
use crate::slots;
use crate::wasm::{I32_WRAP, I64_EXT_S, I64_EXT_U};

const QUAD_BYTES: u8 = 16;
const HALVES: u8 = 2;
const SMOV_TO_X: u8 = 1;
const HALF_BYTES: u8 = 8;
const TABLE_STRIDE: u64 = 16;
const SWAP_HALVES: [u8; LANE_BYTES] = [8, 9, 10, 11, 12, 13, 14, 15, 0, 1, 2, 3, 4, 5, 6, 7];
const ACROSS_SCRATCH: u32 = LQ;

pub fn tbl(e: &mut Emit<'_>, v: &V) {
    let mut j: u8 = 0;
    while j < v.sh {
        get(e, v.n.wrapping_add(j));
        get(e, v.m);
        if j > 0 {
            let offset = byte_lanes(TABLE_STRIDE * u64::from(j));
            k128(e, offset, offset);
            e.vop(pick(&SUB, SIZE_B));
        }
        e.vop(I8X16_SWIZZLE);
        if j > 0 {
            e.vop(V128_OR);
        }
        j = j.wrapping_add(1);
    }
    if v.x == TBX_KEEP {
        get(e, v.d);
        get(e, v.m);
        let limit = byte_lanes(TABLE_STRIDE * u64::from(v.sh));
        k128(e, limit, limit);
        e.vop(I8X16_LT_U);
        e.vop(V128_BITSELECT);
    }
    slots::set_vq(e, v.d, v.q);
}

fn lane_count(v: &V) -> u8 {
    (if v.q { QUAD_BYTES } else { HALF_BYTES }) >> v.size
}

fn rotated_lanes(lanes: u8, element_bytes: u8) -> [u8; LANE_BYTES] {
    let mut idx = [0; LANE_BYTES];
    let mut i: u8 = 0;
    while i < QUAD_BYTES {
        idx[usize::from(i)] = i.wrapping_add(lanes.wrapping_mul(element_bytes)) % QUAD_BYTES;
        i = i.wrapping_add(1);
    }
    idx
}

pub fn across(e: &mut Emit<'_>, v: &V) {
    let element_bytes = 1_u8 << v.size;
    let mut lanes = lane_count(v);
    get(e, v.n);
    while lanes > 1 {
        lanes /= HALVES;
        e.set(ACROSS_SCRATCH);
        e.get(ACROSS_SCRATCH);
        e.get(ACROSS_SCRATCH);
        e.get(ACROSS_SCRATCH);
        shuffle(e, &rotated_lanes(lanes, element_bytes));
        e.vop(v.code);
    }
    e.vlane(
        match v.size {
            SIZE_B => I8X16_EXTRACT_LANE_U,
            SIZE_H => I16X8_EXTRACT_LANE_U,
            _ => I32X4_EXTRACT_LANE,
        },
        0,
    );
    e.op(I64_EXT_U);
    slots::set_scalar(e, low_half(v.d));
}

fn pair_lanes(v: &V, odd: u8) -> [u8; LANE_BYTES] {
    let element_bytes = 1_u8 << v.size;
    let per_source = lane_count(v);
    let half = per_source / HALVES;
    let mut idx = [0; LANE_BYTES];
    let mut i: u8 = 0;
    while i < QUAD_BYTES {
        let lane = (i / element_bytes) % per_source;
        let byte = i % element_bytes;
        let source = if lane < half {
            (HALVES * lane + odd) * element_bytes
        } else {
            QUAD_BYTES + (HALVES * (lane - half) + odd) * element_bytes
        };
        idx[usize::from(i)] = source.wrapping_add(byte);
        i = i.wrapping_add(1);
    }
    idx
}

pub fn pair(e: &mut Emit<'_>, v: &V) {
    let mut odd: u8 = 0;
    while odd < HALVES {
        get(e, v.n);
        get(e, v.m);
        shuffle(e, &pair_lanes(v, odd));
        if odd == 0 {
            e.set(LQ);
        }
        odd = odd.wrapping_add(1);
    }
    e.set(LQ + 1);
    e.get(LQ);
    e.get(LQ + 1);
    e.vop(v.code);
    slots::set_vq(e, v.d, v.q);
}

pub fn paird(e: &mut Emit<'_>, v: &V) {
    get(e, v.n);
    get(e, v.n);
    get(e, v.n);
    shuffle(e, &SWAP_HALVES);
    e.vop(pick(&ADD, SIZE_D));
    slots::set_v64(e, v.d);
}

pub fn long(e: &mut Emit<'_>, v: &V) {
    match v.x {
        LONG_MULL | super::select::LONG_MLAL | super::select::LONG_MLSL => {
            if v.x != LONG_MULL {
                get(e, v.d);
            }
            get(e, v.n);
            get_m(e, v);
            e.vop(v.code);
            if v.x != LONG_MULL {
                e.vop(v.code2);
            }
        }
        LONG_ADDSUB_LONG => {
            get(e, v.n);
            e.vop(v.code);
            get(e, v.m);
            e.vop(v.code);
            e.vop(v.code2);
        }
        _ => {
            get(e, v.n);
            get(e, v.m);
            e.vop(v.code);
            e.vop(v.code2);
        }
    }
    slots::set_v(e, v.d);
}

pub fn smov(e: &mut Emit<'_>, v: &V) {
    get(e, v.n);
    e.vlane(v.code, v.sh);
    e.op(if v.x == SMOV_TO_X { I64_EXT_S } else { I64_EXT_U });
    slots::set(e, general(v.d));
}

pub fn insx(e: &mut Emit<'_>, v: &V) {
    get(e, v.d);
    slots::get(e, general(v.n));
    e.op(I32_WRAP);
    e.vlane(v.code, v.sh);
    slots::set_v(e, v.d);
}
