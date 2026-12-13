use kwemu_state::field::LOW_WORD_MASK;
use kwemu_state::frame::ZR_SLOT;
use kwemu_state::status::{FPCR_FZ, FPCR_RMODE_SHIFT, FPSR_IOC, FPSR_IXC};

use super::emit::{and_mask, fzero};
use super::usage::{general, low_half};
use super::{Fast, Kind};
use crate::emit::Emit;
use crate::locals::{L_CPU, L_T, L_U, L_X};
use crate::offsets::{FPCR_OFF, FPSR_OFF};
use crate::placement::Placement;
use crate::slots;
use crate::usage::At;
use crate::wasm::{
    DROP, ELSE, F32_CONVERT_I64_S, F32_CONVERT_I64_U, F32_DEMOTE, F32_EQ, F32_REINTERPRET, F32_SQRT, F64_ADD,
    F64_CONVERT_I64_S, F64_CONVERT_I64_U, F64_DIV, F64_EQ, F64_GT, F64_LT, F64_MUL, F64_NE, F64_PROMOTE,
    F64_REINTERPRET, F64_SQRT, F64_SUB, F64_TRUNC, I32_AND, I32_EQZ, I32_LOAD, I32_OR, I32_REINTERPRET,
    I32_SHL, I32_STORE, I32_WRAP, I64_AND, I64_CLZ, I64_CTZ, I64_EQ, I64_EQZ, I64_EXT_U, I64_GT_S, I64_LE_U,
    I64_LOAD, I64_LT_S, I64_LT_U, I64_NE, I64_REINTERPRET, I64_SHL, I64_SHR_S, I64_SHR_U, I64_STORE, I64_SUB,
    I64_TRUNC_F64_S, I64_TRUNC_F64_U, IF, SELECT, VOID_T,
};

const F32_ADD: u8 = 0x92;
const F32_SUB: u8 = 0x93;
const F32_MUL: u8 = 0x94;
const F32_DIV: u8 = 0x95;
const F32_MIN: u8 = 0x96;
const F32_MAX: u8 = 0x97;
const F32_NEG: u8 = 0x8c;
const F32_NE: u8 = 0x5c;
const F64_ABS: u8 = 0x99;
const F64_NEG: u8 = 0x9a;
const F64_MIN: u8 = 0xa4;
const F64_MAX: u8 = 0xa5;

#[derive(Clone, Copy)]
struct Pair {
    double: u8,
    single: u8,
}

const ADD: Pair = Pair { double: F64_ADD, single: F32_ADD };
const SUB: Pair = Pair { double: F64_SUB, single: F32_SUB };
const MUL: Pair = Pair { double: F64_MUL, single: F32_MUL };
const DIV: Pair = Pair { double: F64_DIV, single: F32_DIV };
const MIN: Pair = Pair { double: F64_MIN, single: F32_MIN };
const MAX: Pair = Pair { double: F64_MAX, single: F32_MAX };
const NEG: Pair = Pair { double: F64_NEG, single: F32_NEG };
const NE: Pair = Pair { double: F64_NE, single: F32_NE };
const SQRT: Pair = Pair { double: F64_SQRT, single: F32_SQRT };

const T0: u32 = L_T;
const T1: u32 = L_T + 1;
const T2: u32 = L_T + 2;
const T3: u32 = L_T + 3;
const T4: u32 = L_T + 4;
const T5: u32 = L_T + 5;
const T6: u32 = L_T + 6;
const T7: u32 = L_T + 7;
const U_PRODUCT: u32 = L_U + 2;
const U_PRODUCT_ERROR: u32 = L_U + 3;
const U_SPLIT_A_HIGH: u32 = L_U + 4;
const U_SPLIT_A_LOW: u32 = L_U + 5;
const U_SPLIT_B_HIGH: u32 = L_U + 6;
const U_SPLIT_B_LOW: u32 = L_U + 7;

const WORD_ALIGNMENT: u8 = 2;
const QWORD_ALIGNMENT: u8 = 3;
const SINGLE_TOP: u64 = 56;
const DOUBLE_TOP: u64 = 53;
const SINGLE_SHIFT: u64 = 33;
const DOUBLE_SHIFT: u64 = 1;
const EXPONENT_LOW_MARGIN: u64 = 2;
const EXPONENT_HIGH_MARGIN: u64 = 3;
const SINGLE_EXPONENT_MAX: u64 = 0xff;
const DOUBLE_EXPONENT_MAX: u64 = 0x7ff;
const DOUBLE_EXPONENT_SHIFT: u64 = 52;
const FMA_EXPONENT_LOW: u64 = 580;
const FMA_EXPONENT_SPAN: u64 = 881;
const SPLIT_FACTOR: f64 = 134_217_729.0;
const ERROR_WEIGHT: f64 = 2.0;
const HALF_ULP_FACTOR: f64 = 0.99;
const SINGLE_TIE_MASK: u64 = 0x1fff_ffff;
const SINGLE_TIE_VALUE: u64 = 0x1000_0000;
const DOUBLE_FRACTION_MASK: u64 = 0x000f_ffff_ffff_ffff;
const DOUBLE_EXPONENT_MASK: u64 = 0x7ff0_0000_0000_0000;
const PRECISION_SHIFT: u64 = 53;
const SINGLE_NAN_LIMIT: u64 = 0x7f80_0000;
const SINGLE_ABS_MASK: u64 = 0x7fff_ffff;
const WORD_SHIFT: u64 = 32;
const DOUBLE_PRECISION: u64 = 53;
const SINGLE_PRECISION: u64 = 24;
const REGISTER_BITS: u64 = 64;
const FMAX_MIN_BIT: u8 = 1;
const FMADD_NEGATE_ADDEND: u8 = 2;
const FMADD_PRODUCT_SHIFT: u8 = 1;
const OP_SUBTRACT: u8 = 3;
const OP_ADD: u8 = 2;
const OP_MUL: u8 = 0;
const OP_DIV: u8 = 1;
const UNSIGNED: u8 = 1;
const DOUBLE_FORM: u8 = 1;
const TWO_POW_32: f64 = 4_294_967_296.0;
const TWO_POW_63: f64 = 9_223_372_036_854_775_808.0;
const TWO_POW_64: f64 = 18_446_744_073_709_551_616.0;
const BELOW_MIN_I64: f64 = -TWO_POW_63 - 2048.0;
const BELOW_MIN_I32: f64 = -2_147_483_649.0;
const ABOVE_MAX_I32: f64 = 2_147_483_648.0;
const MINUS_ONE: f64 = -1.0;
const WIDTH_I64: u32 = 63;
const WIDTH_I32: u32 = 31;
const FPCR_FAST_MASK: u32 = FPCR_FZ | (3 << FPCR_RMODE_SHIFT);

fn fop(e: &mut Emit<'_>, double: bool, pair: Pair) {
    e.op(if double { pair.double } else { pair.single });
}

fn push_f(e: &mut Emit<'_>, local: u32, double: bool) {
    e.get(local);
    if double {
        e.op(F64_REINTERPRET);
    } else {
        e.op(I32_WRAP);
        e.op(F32_REINTERPRET);
    }
}

fn pop_f(e: &mut Emit<'_>, local: u32, double: bool) {
    if double {
        e.op(I64_REINTERPRET);
    } else {
        e.op(I32_REINTERPRET);
        e.op(I64_EXT_U);
    }
    e.set(local);
}

fn push_single_as_double(e: &mut Emit<'_>, local: u32) {
    push_f(e, local, false);
    e.op(F64_PROMOTE);
}

fn source_local(e: &mut Emit<'_>, slot: u8, scratch: u32) -> u32 {
    if !e.simd {
        return slots::local(slot);
    }
    slots::get(e, slot);
    e.set(scratch);
    scratch
}

fn in_range(e: &mut Emit<'_>, local: u32, double: bool) {
    let (top, shift, max) = if double {
        (DOUBLE_TOP, DOUBLE_SHIFT, DOUBLE_EXPONENT_MAX)
    } else {
        (SINGLE_TOP, SINGLE_SHIFT, SINGLE_EXPONENT_MAX)
    };
    e.get(local);
    e.k64(shift);
    e.op(I64_SHL);
    e.k64(EXPONENT_LOW_MARGIN << top);
    e.op(I64_SUB);
    e.k64((max - EXPONENT_HIGH_MARGIN) << top);
    e.op(I64_LT_U);
}

fn is_zero(e: &mut Emit<'_>, local: u32, double: bool) {
    e.get(local);
    if double {
        e.k64(DOUBLE_SHIFT);
        e.op(I64_SHL);
        e.op(I64_EQZ);
    } else {
        e.op(I32_WRAP);
        e.k32(1);
        e.op(I32_SHL);
        e.op(I32_EQZ);
    }
}

fn in_range_or_zero(e: &mut Emit<'_>, local: u32, double: bool) {
    in_range(e, local, double);
    is_zero(e, local, double);
    e.op(I32_OR);
}

fn fma_range_double(e: &mut Emit<'_>, local: u32) {
    e.get(local);
    e.k64(DOUBLE_EXPONENT_SHIFT);
    e.op(I64_SHR_U);
    e.k64(DOUBLE_EXPONENT_MAX);
    e.op(I64_AND);
    e.k64(FMA_EXPONENT_LOW);
    e.op(I64_SUB);
    e.k64(FMA_EXPONENT_SPAN);
    e.op(I64_LT_U);
}

fn fma_range_or_zero_double(e: &mut Emit<'_>, local: u32) {
    fma_range_double(e, local);
    is_zero(e, local, true);
    e.op(I32_OR);
}

fn two_sum(e: &mut Emit<'_>, double: bool, (la, lb): (u32, u32), (sum, error, temp): (u32, u32, u32)) {
    push_f(e, la, double);
    push_f(e, lb, double);
    fop(e, double, ADD);
    pop_f(e, sum, double);
    push_f(e, sum, double);
    push_f(e, la, double);
    fop(e, double, SUB);
    pop_f(e, temp, double);
    push_f(e, la, double);
    push_f(e, sum, double);
    push_f(e, temp, double);
    fop(e, double, SUB);
    fop(e, double, SUB);
    push_f(e, lb, double);
    push_f(e, temp, double);
    fop(e, double, SUB);
    fop(e, double, ADD);
    pop_f(e, error, double);
}

fn split_double(e: &mut Emit<'_>, local: u32, (high, low): (u32, u32)) {
    push_f(e, local, true);
    e.kf(SPLIT_FACTOR);
    e.op(F64_MUL);
    pop_f(e, T3, true);
    push_f(e, T3, true);
    push_f(e, T3, true);
    push_f(e, local, true);
    e.op(F64_SUB);
    e.op(F64_SUB);
    pop_f(e, high, true);
    push_f(e, local, true);
    push_f(e, high, true);
    e.op(F64_SUB);
    pop_f(e, low, true);
}

fn fpcr_fast(e: &mut Emit<'_>) {
    e.get(L_X);
    e.addr();
    e.mem(I32_LOAD, WORD_ALIGNMENT, FPCR_OFF);
    e.k32(FPCR_FAST_MASK.cast_signed());
    e.op(I32_AND);
    e.op(I32_EQZ);
}

fn fast_ixc(e: &mut Emit<'_>, save: Option<u32>) {
    let ixc = u64::from(FPSR_IXC) << WORD_SHIFT;
    e.get(L_X);
    e.addr();
    e.mem(I64_LOAD, WORD_ALIGNMENT, FPCR_OFF);
    if let Some(local) = save {
        e.tee(local);
    }
    e.k64(u64::from(FPCR_FAST_MASK) | ixc);
    e.op(I64_AND);
    e.k64(ixc);
    e.op(I64_EQ);
}

fn fast_from(e: &mut Emit<'_>, local: u32) {
    e.get(local);
    e.k64(u64::from(FPCR_FAST_MASK));
    e.op(I64_AND);
    e.op(I64_EQZ);
}

fn fz_clear(e: &mut Emit<'_>) {
    e.get(L_X);
    e.addr();
    e.mem(I32_LOAD, WORD_ALIGNMENT, FPCR_OFF);
    e.k32(FPCR_FZ.cast_signed());
    e.op(I32_AND);
    e.op(I32_EQZ);
}

fn wide(e: &mut Emit<'_>, local: u32, precision: u64) {
    e.k64(REGISTER_BITS);
    e.get(local);
    e.op(I64_CLZ);
    e.op(I64_SUB);
    e.get(local);
    e.op(I64_CTZ);
    e.op(I64_SUB);
    e.k64(precision);
    e.op(I64_GT_S);
}

fn or_ixc_if(e: &mut Emit<'_>) {
    e.open(IF, VOID_T);
    e.get(L_X);
    e.addr();
    e.get(L_X);
    e.addr();
    e.mem(I32_LOAD, WORD_ALIGNMENT, FPSR_OFF);
    e.k32(FPSR_IXC.cast_signed());
    e.op(I32_OR);
    e.mem(I32_STORE, WORD_ALIGNMENT, FPSR_OFF);
    e.close();
}

fn or_fpsr(e: &mut Emit<'_>, local: u32) {
    e.get(L_X);
    e.addr();
    e.get(L_X);
    e.addr();
    e.mem(I32_LOAD, WORD_ALIGNMENT, FPSR_OFF);
    e.get(local);
    e.op(I32_WRAP);
    e.op(I32_OR);
    e.mem(I32_STORE, WORD_ALIGNMENT, FPSR_OFF);
}

const READ_SLOTS: usize = 3;

fn read_slots(f: &Fast) -> [u8; READ_SLOTS] {
    let zero = ZR_SLOT;
    match f.kind {
        Kind::Cvtf => [general(f.n), zero, zero],
        Kind::Farith | Kind::Fminmax => [low_half(f.n), low_half(f.m), zero],
        Kind::Fmadd => [low_half(f.n), low_half(f.m), low_half(f.a)],
        _ => [low_half(f.n), zero, zero],
    }
}

fn slow(e: &mut Emit<'_>, f: &Fast, at: &At<'_>) {
    if !e.table {
        return e.hand_back(at.k, at.pc);
    }
    for slot in read_slots(f) {
        if slot == ZR_SLOT {
            continue;
        }
        e.get(L_X);
        e.addr();
        slots::get(e, slot);
        e.mem(I64_STORE, QWORD_ALIGNMENT, slots::off(slot));
    }
    e.get(L_X);
    e.get(L_CPU);
    e.k64(u64::from(f.raw));
    Placement::pc(e, at.pc);
    e.call_table(e.generics.address);
    e.op(DROP);
    if f.kind != Kind::Cvtz {
        return slots::load_v(e, f.d);
    }
    let target = general(f.d);
    if target == ZR_SLOT {
        return;
    }
    e.get(L_X);
    e.addr();
    e.mem(I64_LOAD, QWORD_ALIGNMENT, slots::off(target));
    slots::set(e, target);
}

fn store_result(e: &mut Emit<'_>, f: &Fast) {
    e.get(T0);
    slots::set_scalar(e, low_half(f.d));
}

fn else_slow(e: &mut Emit<'_>, f: &Fast, at: &At<'_>) {
    e.op(ELSE);
    slow(e, f, at);
    e.close();
}

fn hot_test(e: &mut Emit<'_>, f: &Fast) {
    if f.kind == Kind::Fcvt && f.h != DOUBLE_FORM {
        fpcr_fast(e);
    } else {
        fast_ixc(e, Some(T7));
    }
    e.op(I32_AND);
    e.open(IF, VOID_T);
    store_result(e, f);
    e.op(ELSE);
}

pub fn fminmax(e: &mut Emit<'_>, f: &Fast, at: &At<'_>) {
    let double = f.h == DOUBLE_FORM;
    let ln = source_local(e, low_half(f.n), T4);
    let lm = source_local(e, low_half(f.m), T5);
    push_f(e, ln, double);
    push_f(e, lm, double);
    fop(e, double, if f.op & FMAX_MIN_BIT != 0 { MIN } else { MAX });
    pop_f(e, T0, double);
    fz_clear(e);
    push_f(e, T0, double);
    push_f(e, T0, double);
    e.op(if double { F64_EQ } else { F32_EQ });
    e.op(I32_AND);
    e.open(IF, VOID_T);
    store_result(e, f);
    else_slow(e, f, at);
}

fn fmadd_single(
    e: &mut Emit<'_>,
    (ln, lm, la): (u32, u32, u32),
    (negate_product, negate_addend): (bool, bool),
) {
    in_range_or_zero(e, ln, false);
    in_range_or_zero(e, lm, false);
    in_range_or_zero(e, la, false);
    e.op(I32_AND);
    e.op(I32_AND);
    e.op(I32_AND);
    e.open(IF, VOID_T);
    push_single_as_double(e, ln);
    if negate_product {
        e.op(F64_NEG);
    }
    push_single_as_double(e, lm);
    e.op(F64_MUL);
    push_single_as_double(e, la);
    if negate_addend {
        e.op(F64_NEG);
    }
    e.op(F64_ADD);
    e.op(I64_REINTERPRET);
    e.set(T2);
    push_f(e, T2, true);
    e.op(F32_DEMOTE);
    pop_f(e, T0, false);
    in_range(e, T0, false);
    e.get(T2);
    e.k64(SINGLE_TIE_MASK);
    e.op(I64_AND);
    e.k64(SINGLE_TIE_VALUE);
    e.op(I64_NE);
    e.op(I32_AND);
    e.op(I64_EXT_U);
    e.set(T7);
    e.close();
}

fn two_product(e: &mut Emit<'_>, lm: u32) {
    split_double(e, L_U, (U_SPLIT_A_HIGH, U_SPLIT_A_LOW));
    split_double(e, lm, (U_SPLIT_B_HIGH, U_SPLIT_B_LOW));
    push_f(e, L_U, true);
    push_f(e, lm, true);
    e.op(F64_MUL);
    pop_f(e, U_PRODUCT, true);
    push_f(e, U_SPLIT_A_HIGH, true);
    push_f(e, U_SPLIT_B_HIGH, true);
    e.op(F64_MUL);
    push_f(e, U_PRODUCT, true);
    e.op(F64_SUB);
    push_f(e, U_SPLIT_A_HIGH, true);
    push_f(e, U_SPLIT_B_LOW, true);
    e.op(F64_MUL);
    e.op(F64_ADD);
    push_f(e, U_SPLIT_A_LOW, true);
    push_f(e, U_SPLIT_B_HIGH, true);
    e.op(F64_MUL);
    e.op(F64_ADD);
    push_f(e, U_SPLIT_A_LOW, true);
    push_f(e, U_SPLIT_B_LOW, true);
    e.op(F64_MUL);
    e.op(F64_ADD);
    pop_f(e, U_PRODUCT_ERROR, true);
}

fn fmadd_double_check(e: &mut Emit<'_>) {
    fma_range_double(e, T0);
    e.get(T0);
    e.k64(DOUBLE_FRACTION_MASK);
    e.op(I64_AND);
    e.k64(0);
    e.op(I64_NE);
    e.op(I32_AND);
    push_f(e, T1, true);
    e.op(F64_ABS);
    e.kf(ERROR_WEIGHT);
    push_f(e, U_SPLIT_B_LOW, true);
    e.op(F64_ABS);
    e.op(F64_MUL);
    e.op(F64_ADD);
    e.get(T0);
    e.k64(DOUBLE_EXPONENT_MASK);
    e.op(I64_AND);
    e.k64(PRECISION_SHIFT << DOUBLE_EXPONENT_SHIFT);
    e.op(I64_SUB);
    e.op(F64_REINTERPRET);
    e.kf(HALF_ULP_FACTOR);
    e.op(F64_MUL);
    e.op(F64_LT);
    e.op(I32_AND);
    e.op(I64_EXT_U);
    e.set(T7);
}

fn fmadd_double(
    e: &mut Emit<'_>,
    (ln, lm, la): (u32, u32, u32),
    (negate_product, negate_addend): (bool, bool),
) {
    fma_range_or_zero_double(e, ln);
    fma_range_or_zero_double(e, lm);
    fma_range_or_zero_double(e, la);
    e.op(I32_AND);
    e.op(I32_AND);
    e.op(I32_AND);
    e.open(IF, VOID_T);
    push_f(e, ln, true);
    if negate_product {
        e.op(F64_NEG);
    }
    pop_f(e, L_U, true);
    push_f(e, la, true);
    if negate_addend {
        e.op(F64_NEG);
    }
    pop_f(e, T2, true);
    two_product(e, lm);
    two_sum(e, true, (U_PRODUCT, T2), (U_SPLIT_A_HIGH, U_SPLIT_A_LOW, T3));
    two_sum(e, true, (U_SPLIT_A_LOW, U_PRODUCT_ERROR), (U_SPLIT_B_HIGH, U_SPLIT_B_LOW, T3));
    two_sum(e, true, (U_SPLIT_A_HIGH, U_SPLIT_B_HIGH), (T0, T1, T3));
    fmadd_double_check(e);
    e.close();
}

pub fn fmadd(e: &mut Emit<'_>, f: &Fast, at: &At<'_>) {
    let double = f.h == DOUBLE_FORM;
    let ln = source_local(e, low_half(f.n), T4);
    let lm = source_local(e, low_half(f.m), T5);
    let la = source_local(e, low_half(f.a), T6);
    let negate_addend = f.op & FMADD_NEGATE_ADDEND != 0;
    let negate_product = ((f.op >> FMADD_PRODUCT_SHIFT) ^ (f.op & 1)) != 0;
    e.k64(0);
    e.set(T7);
    fast_ixc(e, None);
    let signs = (negate_product, negate_addend);
    if double {
        fmadd_double(e, (ln, lm, la), signs);
    } else {
        fmadd_single(e, (ln, lm, la), signs);
    }
    e.get(T7);
    e.op(I32_WRAP);
    e.open(IF, VOID_T);
    store_result(e, f);
    else_slow(e, f, at);
}

fn arith_result(e: &mut Emit<'_>, f: &Fast, (ln, lm): (u32, u32)) {
    let double = f.h == DOUBLE_FORM;
    push_f(e, ln, double);
    push_f(e, lm, double);
    fop(
        e,
        double,
        match f.op {
            OP_MUL => MUL,
            OP_DIV => DIV,
            OP_ADD => ADD,
            _ => SUB,
        },
    );
    pop_f(e, T0, double);
    in_range(e, T0, double);
}

fn cold_add_sub(e: &mut Emit<'_>, f: &Fast, at: &At<'_>, (ln, lm): (u32, u32)) {
    let double = f.h == DOUBLE_FORM;
    push_f(e, T0, double);
    push_f(e, ln, double);
    fop(e, double, SUB);
    pop_f(e, T2, double);
    push_f(e, ln, double);
    push_f(e, T0, double);
    push_f(e, T2, double);
    fop(e, double, SUB);
    fop(e, double, SUB);
    push_f(e, lm, double);
    if f.op == OP_SUBTRACT {
        fop(e, double, NEG);
    }
    push_f(e, T2, double);
    fop(e, double, SUB);
    fop(e, double, ADD);
    pop_f(e, T3, double);
    in_range_or_zero(e, T0, double);
    push_f(e, T3, double);
    push_f(e, T3, double);
    fop(e, double, SUB);
    fzero(e, double);
    e.op(if double { F64_EQ } else { F32_EQ });
    e.op(I32_AND);
    fast_from(e, T7);
    e.op(I32_AND);
    e.open(IF, VOID_T);
    push_f(e, T3, double);
    fzero(e, double);
    fop(e, double, NE);
    or_ixc_if(e);
    store_result(e, f);
    else_slow(e, f, at);
}

fn cold_exact_or_zero(e: &mut Emit<'_>, f: &Fast, at: &At<'_>, (ln, lm): (u32, u32)) {
    let double = f.h == DOUBLE_FORM;
    if !double {
        in_range(e, T0, false);
        fast_from(e, T7);
        e.op(I32_AND);
        e.open(IF, VOID_T);
        if f.kind == Kind::Fsqrt {
            push_single_as_double(e, T0);
            push_single_as_double(e, T0);
            e.op(F64_MUL);
            push_single_as_double(e, ln);
        } else if f.op == OP_MUL {
            push_single_as_double(e, ln);
            push_single_as_double(e, lm);
            e.op(F64_MUL);
            push_single_as_double(e, T0);
        } else {
            push_single_as_double(e, T0);
            push_single_as_double(e, lm);
            e.op(F64_MUL);
            push_single_as_double(e, ln);
        }
        e.op(F64_NE);
        or_ixc_if(e);
        store_result(e, f);
        e.op(ELSE);
    }
    is_zero(e, ln, double);
    if f.kind == Kind::Farith && f.op == OP_MUL {
        is_zero(e, lm, double);
        e.op(I32_OR);
    }
    if f.kind == Kind::Farith {
        is_zero(e, T0, double);
        e.op(I32_AND);
    }
    fast_from(e, T7);
    e.op(I32_AND);
    e.open(IF, VOID_T);
    store_result(e, f);
    else_slow(e, f, at);
    if !double {
        e.close();
    }
}

pub fn farith(e: &mut Emit<'_>, f: &Fast, at: &At<'_>) {
    let ln = source_local(e, low_half(f.n), T4);
    let lm = source_local(e, low_half(f.m), T5);
    arith_result(e, f, (ln, lm));
    hot_test(e, f);
    if f.op >= OP_ADD {
        cold_add_sub(e, f, at, (ln, lm));
    } else {
        cold_exact_or_zero(e, f, at, (ln, lm));
    }
    e.close();
}

pub fn fsqrt(e: &mut Emit<'_>, f: &Fast, at: &At<'_>) {
    let double = f.h == DOUBLE_FORM;
    let ln = source_local(e, low_half(f.n), T4);
    push_f(e, ln, double);
    fop(e, double, SQRT);
    pop_f(e, T0, double);
    in_range(e, T0, double);
    hot_test(e, f);
    cold_exact_or_zero(e, f, at, (ln, 0));
    e.close();
}

fn extend_integer(e: &mut Emit<'_>, f: &Fast) {
    slots::get(e, general(f.n));
    if !f.q {
        e.k64(WORD_SHIFT);
        e.op(I64_SHL);
        e.k64(WORD_SHIFT);
        e.op(if f.op == UNSIGNED { I64_SHR_U } else { I64_SHR_S });
    }
    e.set(T3);
    e.get(T3);
}

fn convert_opcode(f: &Fast) -> u8 {
    match (f.h == DOUBLE_FORM, f.op == UNSIGNED) {
        (true, true) => F64_CONVERT_I64_U,
        (true, false) => F64_CONVERT_I64_S,
        (false, true) => F32_CONVERT_I64_U,
        (false, false) => F32_CONVERT_I64_S,
    }
}

fn magnitude(e: &mut Emit<'_>, f: &Fast) {
    if f.op == UNSIGNED {
        e.get(T3);
    } else {
        e.k64(0);
        e.get(T3);
        e.op(I64_SUB);
        e.get(T3);
        e.get(T3);
        e.k64(0);
        e.op(I64_LT_S);
        e.op(SELECT);
    }
    e.set(T2);
}

pub fn cvtf(e: &mut Emit<'_>, f: &Fast, at: &At<'_>) {
    let double = f.h == DOUBLE_FORM;
    extend_integer(e, f);
    e.op(convert_opcode(f));
    pop_f(e, T0, double);
    e.k32(1);
    hot_test(e, f);
    fast_from(e, T7);
    e.open(IF, VOID_T);
    store_result(e, f);
    magnitude(e, f);
    wide(e, T2, if double { DOUBLE_PRECISION } else { SINGLE_PRECISION });
    or_ixc_if(e);
    else_slow(e, f, at);
    e.close();
}

pub fn fcvt(e: &mut Emit<'_>, f: &Fast, at: &At<'_>) {
    let double = f.h == DOUBLE_FORM;
    let ln = source_local(e, low_half(f.n), T4);
    if double {
        push_f(e, ln, true);
        e.op(F32_DEMOTE);
        pop_f(e, T0, false);
        in_range(e, T0, false);
    } else {
        push_single_as_double(e, ln);
        pop_f(e, T0, true);
        e.get(ln);
        e.k64(SINGLE_ABS_MASK);
        e.op(I64_AND);
        e.k64(SINGLE_NAN_LIMIT);
        e.op(I64_LE_U);
    }
    hot_test(e, f);
    if !double {
        slow(e, f, at);
        return e.close();
    }
    in_range(e, T0, false);
    is_zero(e, ln, true);
    e.op(I32_OR);
    fast_from(e, T7);
    e.op(I32_AND);
    e.open(IF, VOID_T);
    push_single_as_double(e, T0);
    push_f(e, ln, true);
    e.op(F64_NE);
    or_ixc_if(e);
    store_result(e, f);
    else_slow(e, f, at);
    e.close();
}

struct Bounds {
    low: f64,
    high: f64,
    minimum: u64,
    maximum: u64,
}

fn bounds(f: &Fast) -> Bounds {
    let width = if f.q { WIDTH_I64 } else { WIDTH_I32 };
    let unsigned_max = if f.q { u64::MAX } else { LOW_WORD_MASK };
    if f.op == UNSIGNED {
        let high = if f.q { TWO_POW_64 } else { TWO_POW_32 };
        return Bounds { low: MINUS_ONE, high, minimum: 0, maximum: unsigned_max };
    }
    let (low, high) = if f.q { (BELOW_MIN_I64, TWO_POW_63) } else { (BELOW_MIN_I32, ABOVE_MAX_I32) };
    Bounds { low, high, minimum: 1_u64 << width, maximum: (1_u64 << width) - 1 }
}

fn cvtz_in_range(e: &mut Emit<'_>, f: &Fast) {
    e.op(if f.op == UNSIGNED { I64_TRUNC_F64_U } else { I64_TRUNC_F64_S });
    if !f.q {
        and_mask(e, LOW_WORD_MASK);
    }
    e.set(T0);
    push_f(e, T2, true);
    e.op(F64_TRUNC);
    push_f(e, T2, true);
    e.op(F64_NE);
    e.op(I64_EXT_U);
    e.k64(u64::from(FPSR_IXC.trailing_zeros()));
    e.op(I64_SHL);
    e.set(T1);
}

fn cvtz_saturated(e: &mut Emit<'_>, bounds: &Bounds) {
    e.k64(0);
    e.k64(bounds.minimum);
    e.k64(bounds.maximum);
    e.get(T2);
    e.k64(0);
    e.op(I64_LT_S);
    e.op(SELECT);
    push_f(e, T2, true);
    push_f(e, T2, true);
    e.op(F64_NE);
    e.op(SELECT);
    e.set(T0);
    e.k64(u64::from(FPSR_IOC));
    e.set(T1);
}

pub fn cvtz(e: &mut Emit<'_>, f: &Fast, at: &At<'_>) {
    let ln = source_local(e, low_half(f.n), T4);
    if f.h == DOUBLE_FORM {
        push_f(e, ln, true);
    } else {
        push_single_as_double(e, ln);
    }
    e.op(I64_REINTERPRET);
    e.set(T2);
    let range = bounds(f);
    fz_clear(e);
    e.open(IF, VOID_T);
    push_f(e, T2, true);
    e.kf(range.low);
    e.op(F64_GT);
    push_f(e, T2, true);
    e.kf(range.high);
    e.op(F64_LT);
    e.op(I32_AND);
    e.open(IF, VOID_T);
    push_f(e, T2, true);
    cvtz_in_range(e, f);
    e.op(ELSE);
    cvtz_saturated(e, &range);
    e.close();
    e.get(T0);
    slots::set(e, general(f.d));
    or_fpsr(e, T1);
    else_slow(e, f, at);
}
