use kwemu_state::field::LOW_WORD_MASK;
use kwemu_state::flags::{C, N, Z};
use kwemu_state::status::FPCR_FZ;

use super::fp;
use super::usage::{general, low_half};
use super::{Fast, Kind};
use crate::emit::Emit;
use crate::flags;
use crate::locals::{L_NZCV, L_T, L_X};
use crate::offsets::{FPCR_OFF, FPSR_OFF};
use crate::simd::{I64X2_SPLAT, V128_AND, V128_ANDNOT, V128_NOT, V128_OR, V128_XOR};
use crate::slots;
use crate::usage::At;
use crate::wasm::{
    F32_EQ, F32_LT, F32_REINTERPRET, F64_EQ, F64_LT, F64_NE, F64_REINTERPRET, I32_AND, I32_LOAD, I32_OR,
    I32_SHR_U, I32_WRAP, I64_AND, I64_LOAD32_U, I64_MUL, I64_OR, I64_SHR_U, I64_XOR, IF, SELECT, VOID_T,
};

const F32_CONST: u8 = 0x43;
const F32_NE: u8 = 0x5c;
const ALL_ONES: u64 = u64::MAX;
const WORD_ALIGNMENT: u8 = 2;
const HALVES: u8 = 2;
const HIGH_HALF: u8 = 1;
const FZ_SHIFT: i32 = FPCR_FZ.trailing_zeros().cast_signed();
const SINGLE_SIGN: u64 = 1 << (u32::BITS - 1);
const DOUBLE_SIGN: u64 = 1 << (u64::BITS - 1);
const F32_ZERO: [u8; 4] = [0; 4];
const LOGIC_BIC: u8 = 1;
const LOGIC_ORR: u8 = 2;
const LOGIC_ORN: u8 = 3;
const LOGIC_AND: u8 = 0;
const FMOV1_ABS: u8 = 1;
const FMOV1_NEG: u8 = 2;
const DOUBLE_FORM: u8 = 1;
const FPSR_SELECT: u8 = 1;
const T1: u32 = L_T + 1;
const FLAG_N: u64 = N as u64;
const FLAG_Z_C: u64 = (Z | C) as u64;
const FLAG_C: u64 = C as u64;

pub(super) fn and_mask(e: &mut Emit<'_>, mask: u64) {
    if mask != ALL_ONES {
        e.k64(mask);
        e.op(I64_AND);
    }
}

fn fp(e: &mut Emit<'_>, register: u8, double: bool) {
    slots::get(e, low_half(register));
    if double {
        e.op(F64_REINTERPRET);
    } else {
        e.op(I32_WRAP);
        e.op(F32_REINTERPRET);
    }
}

pub(super) fn fzero(e: &mut Emit<'_>, double: bool) {
    if double {
        e.kf(0.0);
    } else {
        e.op(F32_CONST);
        e.ops(&F32_ZERO);
    }
}

fn is_nan(e: &mut Emit<'_>, register: u8, double: bool) {
    fp(e, register, double);
    fp(e, register, double);
    e.op(if double { F64_NE } else { F32_NE });
}

fn second_operand(e: &mut Emit<'_>, f: &Fast, double: bool) {
    if f.zero {
        fzero(e, double);
    } else {
        fp(e, f.m, double);
    }
}

fn emit_to_x(e: &mut Emit<'_>, f: &Fast) {
    slots::get(e, low_half(f.n).wrapping_add(f.h));
    if f.shift != 0 {
        e.k64(u64::from(f.shift));
        e.op(I64_SHR_U);
    }
    and_mask(e, f.mask);
    slots::set(e, general(f.d));
}

fn emit_from_x(e: &mut Emit<'_>, f: &Fast) {
    slots::get(e, general(f.n));
    and_mask(e, f.mask);
    slots::set_scalar(e, low_half(f.d));
}

fn emit_movi(e: &mut Emit<'_>, f: &Fast) {
    e.k64(f.k);
    if e.simd && f.q {
        e.vop(I64X2_SPLAT);
        slots::set_v(e, f.d);
    } else if e.simd || !f.q {
        slots::set_scalar(e, low_half(f.d));
    } else {
        slots::set(e, low_half(f.d));
        e.k64(f.k);
        slots::set(e, low_half(f.d).wrapping_add(HIGH_HALF));
    }
}

fn emit_logic_vector(e: &mut Emit<'_>, f: &Fast) {
    slots::get_v(e, f.n);
    slots::get_v(e, f.m);
    match f.op {
        LOGIC_AND => e.vop(V128_AND),
        LOGIC_BIC => e.vop(V128_ANDNOT),
        LOGIC_ORR => e.vop(V128_OR),
        LOGIC_ORN => {
            e.vop(V128_NOT);
            e.vop(V128_OR);
        }
        _ => e.vop(V128_XOR),
    }
    slots::set_vq(e, f.d, f.q);
}

fn logic_opcode(op: u8) -> u8 {
    match op {
        LOGIC_AND | LOGIC_BIC => I64_AND,
        LOGIC_ORR | LOGIC_ORN => I64_OR,
        _ => I64_XOR,
    }
}

fn logic_half(e: &mut Emit<'_>, f: &Fast, half: u8) {
    if half == HIGH_HALF && !f.q {
        e.k64(0);
    } else {
        slots::get(e, low_half(f.n).wrapping_add(half));
        slots::get(e, low_half(f.m).wrapping_add(half));
        if f.op == LOGIC_BIC || f.op == LOGIC_ORN {
            e.k64(ALL_ONES);
            e.op(I64_XOR);
        }
        e.op(logic_opcode(f.op));
    }
    e.set(L_T + u32::from(half));
}

fn emit_logic_scalar(e: &mut Emit<'_>, f: &Fast) {
    for half in 0..HALVES {
        logic_half(e, f, half);
    }
    e.get(L_T);
    slots::set(e, low_half(f.d));
    e.get(T1);
    slots::set(e, low_half(f.d).wrapping_add(HIGH_HALF));
}

fn emit_dup(e: &mut Emit<'_>, f: &Fast) {
    slots::get(e, general(f.n));
    and_mask(e, f.mask);
    if f.k != 1 {
        e.k64(f.k);
        e.op(I64_MUL);
    }
    if e.simd {
        e.vop(I64X2_SPLAT);
        return slots::set_vq(e, f.d, f.q);
    }
    e.set(L_T);
    e.get(L_T);
    slots::set(e, low_half(f.d));
    if f.q {
        e.get(L_T);
    } else {
        e.k64(0);
    }
    slots::set(e, low_half(f.d).wrapping_add(HIGH_HALF));
}

fn emit_mrs_fp(e: &mut Emit<'_>, f: &Fast) {
    e.get(L_X);
    e.addr();
    e.mem(I64_LOAD32_U, WORD_ALIGNMENT, if f.h == FPSR_SELECT { FPSR_OFF } else { FPCR_OFF });
    slots::set(e, general(f.d));
}

fn emit_fcmp(e: &mut Emit<'_>, f: &Fast, at: &At<'_>) {
    let double = f.h == DOUBLE_FORM;
    is_nan(e, f.n, double);
    if !f.zero {
        is_nan(e, f.m, double);
        e.op(I32_OR);
    }
    e.get(L_X);
    e.addr();
    e.mem(I32_LOAD, WORD_ALIGNMENT, FPCR_OFF);
    e.k32(FZ_SHIFT);
    e.op(I32_SHR_U);
    e.k32(1);
    e.op(I32_AND);
    e.op(I32_OR);
    e.open(IF, VOID_T);
    e.hand_back(at.k, at.pc);
    e.close();
    e.k64(FLAG_N);
    e.k64(FLAG_Z_C);
    e.k64(FLAG_C);
    fp(e, f.n, double);
    second_operand(e, f, double);
    e.op(if double { F64_EQ } else { F32_EQ });
    e.op(SELECT);
    fp(e, f.n, double);
    second_operand(e, f, double);
    e.op(if double { F64_LT } else { F32_LT });
    e.op(SELECT);
    e.set(L_NZCV);
    flags::exact_now(e);
}

fn emit_fmov1(e: &mut Emit<'_>, f: &Fast) {
    let sign = if f.h == DOUBLE_FORM { DOUBLE_SIGN } else { SINGLE_SIGN };
    slots::get(e, low_half(f.n));
    if f.h == 0 {
        and_mask(e, LOW_WORD_MASK);
    }
    match f.op {
        FMOV1_ABS => and_mask(e, !sign),
        FMOV1_NEG => {
            e.k64(sign);
            e.op(I64_XOR);
        }
        _ => {}
    }
    slots::set_scalar(e, low_half(f.d));
}

fn emit_fimm(e: &mut Emit<'_>, f: &Fast) {
    e.k64(f.k);
    slots::set_scalar(e, low_half(f.d));
}

fn emit_fcsel(e: &mut Emit<'_>, f: &Fast) {
    let width = if f.h == DOUBLE_FORM { ALL_ONES } else { LOW_WORD_MASK };
    slots::get(e, low_half(f.n));
    and_mask(e, width);
    slots::get(e, low_half(f.m));
    and_mask(e, width);
    flags::cond(e, u16::try_from(f.k).unwrap_or_default());
    e.op(SELECT);
    slots::set_scalar(e, low_half(f.d));
}

pub fn emit(e: &mut Emit<'_>, f: &Fast, at: &At<'_>) {
    match f.kind {
        Kind::ToX => emit_to_x(e, f),
        Kind::FromX => emit_from_x(e, f),
        Kind::Ins64 => {
            slots::get(e, general(f.n));
            slots::set(e, low_half(f.d).wrapping_add(f.h));
        }
        Kind::Movi => emit_movi(e, f),
        Kind::Logic if e.simd => emit_logic_vector(e, f),
        Kind::Logic => emit_logic_scalar(e, f),
        Kind::Dup => emit_dup(e, f),
        Kind::MrsFp => emit_mrs_fp(e, f),
        Kind::MrsNzcv => {
            flags::nzcv(e);
            slots::set(e, general(f.d));
        }
        Kind::MrsK => {
            e.k64(f.k);
            slots::set(e, general(f.d));
        }
        Kind::Fcmp => emit_fcmp(e, f, at),
        Kind::Fmov1 => emit_fmov1(e, f),
        Kind::Fimm => emit_fimm(e, f),
        Kind::Fcsel => emit_fcsel(e, f),
        Kind::Farith => fp::farith(e, f, at),
        Kind::Fsqrt => fp::fsqrt(e, f, at),
        Kind::Fminmax => fp::fminmax(e, f, at),
        Kind::Fmadd => fp::fmadd(e, f, at),
        Kind::Cvtf => fp::cvtf(e, f, at),
        Kind::Cvtz => fp::cvtz(e, f, at),
        Kind::Fcvt => fp::fcvt(e, f, at),
    }
}
