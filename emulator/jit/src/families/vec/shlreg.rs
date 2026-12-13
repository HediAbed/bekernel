use super::emit_util::{LU, k128};
use super::kind::V;
use super::select::{SHLREG_SIGNED, SIZE_D};
use crate::emit::Emit;
use crate::simd::{I32X4_EXTRACT_LANE, I32X4_REPLACE_LANE, I64X2_EXTRACT_LANE, I64X2_REPLACE_LANE};
use crate::slots;
use crate::wasm::{
    I32_WRAP, I64_EXT_S, I64_EXT_U, I64_GE_S, I64_LT_S, I64_SHL, I64_SHR_S, I64_SHR_U, I64_SUB, SELECT,
};

const BYTE_SHIFT: u64 = 56;
const WORD_LANES: u8 = 4;
const HALF_WORD_LANES: u8 = 2;
const DOUBLE_LANES: u8 = 2;
const WORD_BITS: u64 = 32;
const DOUBLE_BITS: u64 = 64;
const SHIFT_COUNT: u32 = 1;
const RIGHT_COUNT: u32 = 2;
const RESULT_BASE: u32 = 3;

struct Plan {
    double: bool,
    lanes: u8,
    element_bits: u64,
    signed: bool,
}

fn plan(v: &V) -> Plan {
    let double = v.size == SIZE_D;
    let lanes = match (double, v.q) {
        (true, true) => DOUBLE_LANES,
        (true, false) => 1,
        (false, true) => WORD_LANES,
        (false, false) => HALF_WORD_LANES,
    };
    Plan {
        double,
        lanes,
        element_bits: if double { DOUBLE_BITS } else { WORD_BITS },
        signed: v.x == SHLREG_SIGNED,
    }
}

fn extract(e: &mut Emit<'_>, p: &Plan, register: u8, lane: u8, signed: bool) {
    super::emit_util::get(e, register);
    if p.double {
        e.vlane(I64X2_EXTRACT_LANE, lane);
    } else {
        e.vlane(I32X4_EXTRACT_LANE, lane);
        e.op(if signed { I64_EXT_S } else { I64_EXT_U });
    }
}

fn load_operands(e: &mut Emit<'_>, p: &Plan, v: &V, lane: u8) {
    extract(e, p, v.n, lane, p.signed);
    e.set(LU);
    extract(e, p, v.m, lane, false);
    e.k64(BYTE_SHIFT);
    e.op(I64_SHL);
    e.k64(BYTE_SHIFT);
    e.op(I64_SHR_S);
    e.set(LU + SHIFT_COUNT);
}

fn left_part(e: &mut Emit<'_>, p: &Plan) {
    e.get(LU);
    e.get(LU + SHIFT_COUNT);
    e.op(I64_SHL);
    e.k64(0);
    e.get(LU + SHIFT_COUNT);
    e.k64(p.element_bits);
    e.op(I64_LT_S);
    e.op(SELECT);
}

fn right_part(e: &mut Emit<'_>, p: &Plan) {
    e.get(LU);
    e.k64(0);
    e.get(LU + SHIFT_COUNT);
    e.op(I64_SUB);
    e.tee(LU + RIGHT_COUNT);
    if p.signed {
        e.k64(p.element_bits.wrapping_sub(1));
        e.get(LU + RIGHT_COUNT);
        e.k64(p.element_bits);
        e.op(I64_LT_S);
        e.op(SELECT);
        e.op(I64_SHR_S);
    } else {
        e.op(I64_SHR_U);
        e.k64(0);
        e.get(LU + RIGHT_COUNT);
        e.k64(p.element_bits);
        e.op(I64_LT_S);
        e.op(SELECT);
    }
}

fn lane_result(e: &mut Emit<'_>, p: &Plan, v: &V, lane: u8) {
    load_operands(e, p, v, lane);
    left_part(e, p);
    right_part(e, p);
    e.get(LU + SHIFT_COUNT);
    e.k64(0);
    e.op(I64_GE_S);
    e.op(SELECT);
    e.set(LU + RESULT_BASE + u32::from(lane));
}

pub fn shlreg(e: &mut Emit<'_>, v: &V) {
    let p = plan(v);
    let mut lane: u8 = 0;
    while lane < p.lanes {
        lane_result(e, &p, v, lane);
        lane = lane.wrapping_add(1);
    }
    k128(e, 0, 0);
    lane = 0;
    while lane < p.lanes {
        e.get(LU + RESULT_BASE + u32::from(lane));
        if p.double {
            e.vlane(I64X2_REPLACE_LANE, lane);
        } else {
            e.op(I32_WRAP);
            e.vlane(I32X4_REPLACE_LANE, lane);
        }
        lane = lane.wrapping_add(1);
    }
    slots::set_vq(e, v.d, v.q);
}
