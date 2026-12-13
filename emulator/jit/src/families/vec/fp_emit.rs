use kwemu_state::status::{FPCR_FZ, FPCR_RMODE_SHIFT, FPSR_IXC};

use super::emit_util::{LQ, LQ1, LQ2, LQ3, LQ4, REGISTER_MASK, get, get_m, k32x4, k64x2, k128, shuffle};
use super::kind::{Kind, V};
use super::select::{FP_DIV, FP_MLA_SUB, FP_MUL, SIZE_D};
use crate::emit::Emit;
use crate::locals::L_X;
use crate::offsets::{FPCR_OFF, FPSR_OFF};
use crate::placement::Placement;
use crate::simd::{
    F32X4_DEMOTE_F64X2_ZERO, F32X4_EQ, F32X4_GE, F32X4_GT, F32X4_LT, F64X2_ADD, F64X2_EQ, F64X2_MUL,
    F64X2_NEG, F64X2_PROMOTE_LOW_F32X4, I32X4_ALL_TRUE, I32X4_EQ, I32X4_LT_U, I32X4_SHL, I32X4_SHR_U,
    I32X4_SUB, I64X2_ALL_TRUE, I64X2_EQ, I64X2_GT_S, I64X2_LT_S, I64X2_NE, I64X2_SHL, I64X2_SHR_U, V128_AND,
    V128_OR,
};
use crate::slots;
use crate::usage::At;
use crate::wasm::{DROP, ELSE, I32_AND, I32_EQZ, I32_LOAD, I32_SHR_U, IF, VOID_T};

const FPCR_ROUNDING_FIELD: u32 = 3;
const FPCR_FAST_MASK: u32 = FPCR_FZ | (FPCR_ROUNDING_FIELD << FPCR_RMODE_SHIFT);
const WORD_ALIGNMENT: u8 = 2;
const SINGLE_NEUTRAL_FIRST: u32 = 0x4080_0000;
const SINGLE_NEUTRAL_SECOND: u32 = 0x3f80_0000;
const MINUS_ONE: u32 = 0xbf80_0000;
const TWO_TO_32: u32 = 0x4f80_0000;
const MINUS_TWO_TO_31: u32 = 0xcf00_0000;
const TWO_TO_31: u32 = 0x4f00_0000;
const HIGH_LANES_FROM_NEUTRAL: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 24, 25, 26, 27, 28, 29, 30, 31];
const SWAP_HALVES: [u8; 16] = [8, 9, 10, 11, 12, 13, 14, 15, 0, 1, 2, 3, 4, 5, 6, 7];
const JOIN_HALVES: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 16, 17, 18, 19, 20, 21, 22, 23];
const DOUBLE_EXPONENT_LEFT: i32 = 1;
const DOUBLE_EXPONENT_RIGHT: i32 = 53;
const SINGLE_EXPONENT_LEFT: i32 = 1;
const SINGLE_EXPONENT_RIGHT: i32 = 24;
const SINGLE_EXPONENT_BIAS: u32 = 2;
const SINGLE_EXPONENT_SPAN: u32 = 252;
const DOUBLE_EXPONENT_MIN: u64 = 1;
const DOUBLE_EXPONENT_MAX: u64 = 2046;
const PRODUCT_EXPONENT_MIN: u64 = 897;
const PRODUCT_EXPONENT_MAX: u64 = 1150;
const PRODUCT_LOW_MASK: u64 = 0x1fff_ffff;
const PRODUCT_HALF_ULP: u64 = 0x1000_0000;
const EXPONENT_SCRATCH: u32 = 5;
const CVT_UNSIGNED: u8 = 1;

fn fpcr_fast(e: &mut Emit<'_>) {
    e.get(L_X);
    e.addr();
    e.mem(I32_LOAD, WORD_ALIGNMENT, FPCR_OFF);
    e.k32(FPCR_FAST_MASK.cast_signed());
    e.op(I32_AND);
    e.op(I32_EQZ);
}

fn fz_clear(e: &mut Emit<'_>) {
    e.get(L_X);
    e.addr();
    e.mem(I32_LOAD, WORD_ALIGNMENT, FPCR_OFF);
    e.k32(FPCR_FZ.cast_signed());
    e.op(I32_AND);
    e.op(I32_EQZ);
}

fn ixc_set(e: &mut Emit<'_>) {
    e.get(L_X);
    e.addr();
    e.mem(I32_LOAD, WORD_ALIGNMENT, FPSR_OFF);
    e.k32(FPSR_IXC.trailing_zeros().cast_signed());
    e.op(I32_SHR_U);
    e.k32(1);
    e.op(I32_AND);
}

fn slow_path(e: &mut Emit<'_>, v: &V, at: &At<'_>) {
    if !e.table {
        e.hand_back(at.k, at.pc);
        return;
    }
    slots::store_v(e, v.n);
    let binary = matches!(v.k, Kind::FpBin | Kind::FpMinmax | Kind::FpMla | Kind::FpCmp);
    if binary && v.m != v.n {
        slots::store_v(e, v.m);
    }
    if v.k == Kind::FpMla && v.d != v.n && v.d != v.m {
        slots::store_v(e, v.d);
    }
    e.get(L_X);
    e.get(crate::locals::L_CPU);
    e.k64(v.imm);
    Placement::pc(e, at.pc);
    e.call_table(e.generics.address);
    e.op(DROP);
    slots::load_v(e, v.d);
}

fn norm_op(e: &mut Emit<'_>, v: &V, second: bool, neutral: u32) {
    if second {
        get_m(e, v);
    } else {
        get(e, v.n);
    }
    if v.q {
        return;
    }
    k32x4(e, neutral);
    shuffle(e, &HIGH_LANES_FROM_NEUTRAL);
}

fn in_range_mask(e: &mut Emit<'_>, local: u32, double: bool) {
    if double {
        e.get(local);
        e.k32(DOUBLE_EXPONENT_LEFT);
        e.vop(I64X2_SHL);
        e.k32(DOUBLE_EXPONENT_RIGHT);
        e.vop(I64X2_SHR_U);
        e.set(LQ + EXPONENT_SCRATCH);
        e.get(LQ + EXPONENT_SCRATCH);
        k64x2(e, DOUBLE_EXPONENT_MIN);
        e.vop(I64X2_GT_S);
        e.get(LQ + EXPONENT_SCRATCH);
        k64x2(e, DOUBLE_EXPONENT_MAX);
        e.vop(I64X2_LT_S);
        e.vop(V128_AND);
    } else {
        e.get(local);
        e.k32(SINGLE_EXPONENT_LEFT);
        e.vop(I32X4_SHL);
        e.k32(SINGLE_EXPONENT_RIGHT);
        e.vop(I32X4_SHR_U);
        k32x4(e, SINGLE_EXPONENT_BIAS);
        e.vop(I32X4_SUB);
        k32x4(e, SINGLE_EXPONENT_SPAN);
        e.vop(I32X4_LT_U);
    }
}

fn is_zero_mask(e: &mut Emit<'_>, local: u32, double: bool) {
    e.get(local);
    e.k32(1);
    e.vop(if double { I64X2_SHL } else { I32X4_SHL });
    k128(e, 0, 0);
    e.vop(if double { I64X2_EQ } else { I32X4_EQ });
}

fn all_true(e: &mut Emit<'_>, double: bool) {
    e.vop(if double { I64X2_ALL_TRUE } else { I32X4_ALL_TRUE });
}

fn float_eq(double: bool) -> u32 {
    if double { F64X2_EQ } else { F32X4_EQ }
}

fn guarded(e: &mut Emit<'_>, v: &V, at: &At<'_>, fast: impl FnOnce(&mut Emit<'_>)) {
    e.open(IF, VOID_T);
    fast(e);
    e.op(ELSE);
    slow_path(e, v, at);
    e.close();
}

fn fast_conditions(e: &mut Emit<'_>) {
    fpcr_fast(e);
    e.op(I32_AND);
    ixc_set(e);
    e.op(I32_AND);
}

pub fn fp_bin(e: &mut Emit<'_>, v: &V, at: &At<'_>) {
    let double = v.size == SIZE_D;
    let (first, second, result) = (LQ, LQ1, LQ2);
    norm_op(e, v, false, SINGLE_NEUTRAL_FIRST);
    e.set(first);
    norm_op(e, v, true, SINGLE_NEUTRAL_SECOND);
    e.set(second);
    e.get(first);
    e.get(second);
    e.vop(v.code);
    e.set(result);
    in_range_mask(e, result, double);
    is_zero_mask(e, result, double);
    if v.x == FP_MUL {
        is_zero_mask(e, first, double);
        is_zero_mask(e, second, double);
        e.vop(V128_OR);
        e.vop(V128_AND);
    } else if v.x == FP_DIV {
        is_zero_mask(e, first, double);
        e.vop(V128_AND);
    }
    e.vop(V128_OR);
    all_true(e, double);
    fast_conditions(e);
    guarded(e, v, at, |e| {
        e.get(result);
        slots::set_vq(e, v.d, v.q);
    });
}

pub fn fp_sqrt(e: &mut Emit<'_>, v: &V, at: &At<'_>) {
    let double = v.size == SIZE_D;
    let r = LQ + 1;
    norm_op(e, v, false, SINGLE_NEUTRAL_FIRST);
    e.vop(v.code);
    e.set(r);
    in_range_mask(e, r, double);
    is_zero_mask(e, r, double);
    e.vop(V128_OR);
    all_true(e, double);
    fast_conditions(e);
    guarded(e, v, at, |e| {
        e.get(r);
        slots::set_vq(e, v.d, v.q);
    });
}

pub fn fp_minmax(e: &mut Emit<'_>, v: &V, at: &At<'_>) {
    let double = v.size == SIZE_D;
    let r = LQ;
    norm_op(e, v, false, SINGLE_NEUTRAL_FIRST);
    norm_op(e, v, true, SINGLE_NEUTRAL_SECOND);
    e.vop(v.code);
    e.set(r);
    e.get(r);
    e.get(r);
    e.vop(float_eq(double));
    all_true(e, double);
    fz_clear(e);
    e.op(I32_AND);
    guarded(e, v, at, |e| {
        e.get(r);
        slots::set_vq(e, v.d, v.q);
    });
}

pub fn fp_cmp(e: &mut Emit<'_>, v: &V, at: &At<'_>) {
    let double = v.size == SIZE_D;
    let eq = float_eq(double);
    let (a, b) = (LQ, LQ + 1);
    norm_op(e, v, false, SINGLE_NEUTRAL_FIRST);
    e.set(a);
    norm_op(e, v, true, SINGLE_NEUTRAL_SECOND);
    e.set(b);
    e.get(a);
    e.get(a);
    e.vop(eq);
    e.get(b);
    e.get(b);
    e.vop(eq);
    e.vop(V128_AND);
    all_true(e, double);
    fz_clear(e);
    e.op(I32_AND);
    guarded(e, v, at, |e| {
        e.get(a);
        e.get(b);
        e.vop(v.code);
        slots::set_vq(e, v.d, v.q);
    });
}

pub fn fp_cmp0(e: &mut Emit<'_>, v: &V, at: &At<'_>) {
    let double = v.size == SIZE_D;
    let eq = float_eq(double);
    let a = LQ;
    norm_op(e, v, false, SINGLE_NEUTRAL_FIRST);
    e.set(a);
    e.get(a);
    e.get(a);
    e.vop(eq);
    all_true(e, double);
    fz_clear(e);
    e.op(I32_AND);
    guarded(e, v, at, |e| {
        e.get(a);
        k128(e, 0, 0);
        e.vop(v.code);
        slots::set_vq(e, v.d, v.q);
    });
}

fn push_half_f64(e: &mut Emit<'_>, local: u32, high: bool) {
    e.get(local);
    if high {
        k128(e, 0, 0);
        shuffle(e, &SWAP_HALVES);
    }
    e.vop(F64X2_PROMOTE_LOW_F32X4);
}

struct Pair {
    a: u32,
    b: u32,
    d: u32,
    high: bool,
    sub: bool,
    sum: u32,
    result: u32,
}

fn mla_pair(e: &mut Emit<'_>, p: &Pair) {
    push_half_f64(e, p.d, p.high);
    push_half_f64(e, p.a, p.high);
    if p.sub {
        e.vop(F64X2_NEG);
    }
    push_half_f64(e, p.b, p.high);
    e.vop(F64X2_MUL);
    e.vop(F64X2_ADD);
    e.tee(p.sum);
    e.vop(F32X4_DEMOTE_F64X2_ZERO);
    e.set(p.result);
    e.get(p.sum);
    e.k32(DOUBLE_EXPONENT_LEFT);
    e.vop(I64X2_SHL);
    e.k32(DOUBLE_EXPONENT_RIGHT);
    e.vop(I64X2_SHR_U);
    e.set(LQ + EXPONENT_SCRATCH);
    e.get(LQ + EXPONENT_SCRATCH);
    k64x2(e, PRODUCT_EXPONENT_MIN);
    e.vop(I64X2_GT_S);
    e.get(LQ + EXPONENT_SCRATCH);
    k64x2(e, PRODUCT_EXPONENT_MAX);
    e.vop(I64X2_LT_S);
    e.vop(V128_AND);
    e.get(p.sum);
    k64x2(e, PRODUCT_LOW_MASK);
    e.vop(V128_AND);
    k64x2(e, PRODUCT_HALF_ULP);
    e.vop(I64X2_NE);
    e.vop(V128_AND);
    is_zero_mask(e, p.sum, true);
    e.vop(V128_OR);
}

pub fn fp_mla(e: &mut Emit<'_>, v: &V, at: &At<'_>) {
    let sub = v.x == FP_MLA_SUB;
    let (broadcast, sum, low, high, ok) = (LQ, LQ1, LQ2, LQ3, LQ4);
    let n_local = slots::vloc(v.n & REGISTER_MASK);
    let d_local = slots::vloc(v.d & REGISTER_MASK);
    get_m(e, v);
    e.set(broadcast);
    mla_pair(e, &Pair { a: n_local, b: broadcast, d: d_local, high: false, sub, sum, result: low });
    if v.q {
        e.set(ok);
        mla_pair(e, &Pair { a: n_local, b: broadcast, d: d_local, high: true, sub, sum, result: high });
        e.get(ok);
        e.vop(V128_AND);
    }
    e.vop(I64X2_ALL_TRUE);
    fast_conditions(e);
    guarded(e, v, at, |e| {
        e.get(low);
        if v.q {
            e.get(high);
            shuffle(e, &JOIN_HALVES);
        }
        slots::set_v(e, v.d);
    });
}

pub fn fp_cvtf(e: &mut Emit<'_>, v: &V, at: &At<'_>) {
    fpcr_fast(e);
    ixc_set(e);
    e.op(I32_AND);
    guarded(e, v, at, |e| {
        get(e, v.n);
        e.vop(v.code);
        slots::set_vq(e, v.d, v.q);
    });
}

pub fn fp_cvtz(e: &mut Emit<'_>, v: &V, at: &At<'_>) {
    let a = LQ;
    norm_op(e, v, false, SINGLE_NEUTRAL_FIRST);
    e.set(a);
    e.get(a);
    if v.x == CVT_UNSIGNED {
        k32x4(e, MINUS_ONE);
        e.vop(F32X4_GT);
        e.get(a);
        k32x4(e, TWO_TO_32);
        e.vop(F32X4_LT);
    } else {
        k32x4(e, MINUS_TWO_TO_31);
        e.vop(F32X4_GE);
        e.get(a);
        k32x4(e, TWO_TO_31);
        e.vop(F32X4_LT);
    }
    e.vop(V128_AND);
    e.vop(I32X4_ALL_TRUE);
    fz_clear(e);
    e.op(I32_AND);
    ixc_set(e);
    e.op(I32_AND);
    guarded(e, v, at, |e| {
        e.get(a);
        e.vop(v.code);
        slots::set_vq(e, v.d, v.q);
    });
}
