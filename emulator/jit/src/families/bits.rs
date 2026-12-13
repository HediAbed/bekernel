use kwemu_decode::{Kind, Op};
use kwemu_state::field::{DOUBLE_WORD_BITS, LOW_WORD_MASK, WORD_BITS};

use crate::dispatch::{Family, family};
use crate::emit::Emit;
use crate::locals::L_T;
use crate::slots;
use crate::usage::{At, Use, abc, xbit};
use crate::wasm::{
    ELSE, I32_CLZ, I32_DIV_S, I32_ROTR, I32_SHL, I32_SHR_S, I32_SHR_U, I32_T, I32_WRAP, I64_ADD, I64_AND,
    I64_CLZ, I64_DIV_S, I64_DIV_U, I64_EQ, I64_EQZ, I64_EXT_S, I64_EXT_U, I64_MUL, I64_OR, I64_ROTR, I64_SHL,
    I64_SHR_S, I64_SHR_U, I64_SUB, I64_T, I64_XOR, IF,
};

const I32_SUB: u8 = 0x6b;
const ALL_ONES: u64 = u64::MAX;
const HALF_SHIFT: u64 = WORD_BITS as u64;
const WIDE_BITS: u64 = DOUBLE_WORD_BITS as u64;
const SIGN_SHIFT: u64 = WIDE_BITS - 1;
const SWAP_STEPS: [(u64, u64); 3] =
    [(1, 0x5555_5555_5555_5555), (2, 0x3333_3333_3333_3333), (4, 0x0f0f_0f0f_0f0f_0f0f)];
const BYTE_SWAP: (u64, u64) = (8, 0x00ff_00ff_00ff_00ff);
const HALF_SWAP: (u64, u64) = (16, 0x0000_ffff_0000_ffff);
const REV_RBIT: u8 = 0;
const REV_16: u8 = 1;
const REV_32: u8 = 2;
const REV_64: u8 = 3;
const REV_CLZ: u8 = 4;
const REV_CLS: u8 = 5;
const T0: u32 = L_T;
const T1: u32 = L_T + 1;
const T2: u32 = L_T + 2;
const T3: u32 = L_T + 3;
const T4: u32 = L_T + 4;

#[must_use]
pub fn supported(op: &Op) -> bool {
    family(op.kind) == Family::Bits
}

#[must_use]
pub fn usage(op: &Op) -> Use {
    match op.kind {
        Kind::Ubfm | Kind::Sbfm | Kind::Rev1 => Use { read: xbit(op.b), write: xbit(op.a), ..Use::default() },
        Kind::Bfm => Use { read: xbit(op.a) | xbit(op.b), write: xbit(op.a), ..Use::default() },
        Kind::Madd | Kind::Maddl => {
            Use { read: xbit(op.b) | xbit(op.c) | xbit(op.d), write: xbit(op.a), ..Use::default() }
        }
        _ => abc(op),
    }
}

fn shift(e: &mut Emit<'_>, opcode: u8, n: u64) {
    if n != 0 {
        e.k64(n);
        e.op(opcode);
    }
}

fn mask(e: &mut Emit<'_>, m: u64) {
    if m != ALL_ONES {
        e.k64(m);
        e.op(I64_AND);
    }
}

fn lo32(e: &mut Emit<'_>, slot: u8) {
    slots::get(e, slot);
    e.op(I32_WRAP);
}

fn swap(e: &mut Emit<'_>, local: u32, (amount, pattern): (u64, u64)) {
    e.get(local);
    e.k64(amount);
    e.op(I64_SHR_U);
    e.k64(pattern);
    e.op(I64_AND);
    e.get(local);
    e.k64(pattern);
    e.op(I64_AND);
    e.k64(amount);
    e.op(I64_SHL);
    e.op(I64_OR);
    e.set(local);
}

fn product_part(e: &mut Emit<'_>, slot: u8, high: bool, local: u32) {
    slots::get(e, slot);
    if high {
        e.k64(HALF_SHIFT);
        e.op(I64_SHR_U);
    } else {
        e.k64(LOW_WORD_MASK);
        e.op(I64_AND);
    }
    e.set(local);
}

fn mulhu(e: &mut Emit<'_>, b: u8, c: u8) {
    product_part(e, b, false, T0);
    product_part(e, b, true, T1);
    product_part(e, c, false, T2);
    product_part(e, c, true, T3);
    e.get(T1);
    e.get(T2);
    e.op(I64_MUL);
    e.get(T0);
    e.get(T2);
    e.op(I64_MUL);
    e.k64(HALF_SHIFT);
    e.op(I64_SHR_U);
    e.op(I64_ADD);
    e.set(T4);
    e.get(T1);
    e.get(T3);
    e.op(I64_MUL);
    e.get(T4);
    e.k64(HALF_SHIFT);
    e.op(I64_SHR_U);
    e.op(I64_ADD);
    e.get(T0);
    e.get(T3);
    e.op(I64_MUL);
    e.get(T4);
    e.k64(LOW_WORD_MASK);
    e.op(I64_AND);
    e.op(I64_ADD);
    e.k64(HALF_SHIFT);
    e.op(I64_SHR_U);
    e.op(I64_ADD);
}

fn mul_correction(e: &mut Emit<'_>, signed: u8, other: u8) {
    slots::get(e, signed);
    e.k64(SIGN_SHIFT);
    e.op(I64_SHR_S);
    slots::get(e, other);
    e.op(I64_AND);
    e.op(I64_SUB);
}

fn ubfm(e: &mut Emit<'_>, op: &Op) {
    slots::get(e, op.b);
    shift(e, I64_SHL, u64::from(op.d));
    shift(e, I64_SHR_U, u64::from(op.e));
    shift(e, I64_SHL, u64::from(op.f));
    slots::set(e, op.a);
}

fn sbfm(e: &mut Emit<'_>, op: &Op) {
    slots::get(e, op.b);
    shift(e, I64_SHL, u64::from(op.d));
    shift(e, I64_SHR_S, u64::from(op.e));
    shift(e, I64_SHL, u64::from(op.f));
    mask(e, ALL_ONES.wrapping_shr(u32::from(op.g)));
    slots::set(e, op.a);
}

fn bfm(e: &mut Emit<'_>, op: &Op) {
    slots::get(e, op.a);
    mask(e, !op.imm);
    slots::get(e, op.b);
    shift(e, I64_SHL, u64::from(op.d));
    shift(e, I64_SHR_U, u64::from(op.e));
    shift(e, I64_SHL, u64::from(op.f));
    e.op(I64_OR);
    mask(e, ALL_ONES.wrapping_shr(u32::from(op.g)));
    slots::set(e, op.a);
}

fn extr(e: &mut Emit<'_>, op: &Op) {
    let lsb = u64::from(op.d);
    if op.e == 0 {
        slots::get(e, op.c);
        shift(e, I64_SHR_U, lsb);
        slots::get(e, op.b);
        shift(e, I64_SHL, WIDE_BITS.wrapping_sub(lsb));
        e.op(I64_OR);
    } else {
        slots::get(e, op.c);
        mask(e, LOW_WORD_MASK);
        slots::get(e, op.b);
        shift(e, I64_SHL, HALF_SHIFT);
        e.op(I64_OR);
        shift(e, I64_SHR_U, lsb);
        mask(e, LOW_WORD_MASK);
    }
    slots::set(e, op.a);
}

fn variable_shift(e: &mut Emit<'_>, op: &Op) {
    let (wide_op, narrow_op) = match op.kind {
        Kind::Lslv => (I64_SHL, I32_SHL),
        Kind::Lsrv => (I64_SHR_U, I32_SHR_U),
        Kind::Asrv => (I64_SHR_S, I32_SHR_S),
        _ => (I64_ROTR, I32_ROTR),
    };
    if op.d == 0 {
        slots::get(e, op.b);
        slots::get(e, op.c);
        e.op(wide_op);
    } else {
        lo32(e, op.b);
        lo32(e, op.c);
        e.op(narrow_op);
        e.op(I64_EXT_U);
    }
    slots::set(e, op.a);
}

fn accumulate(e: &mut Emit<'_>, subtract: bool) {
    e.op(if subtract { I64_SUB } else { I64_ADD });
}

fn madd(e: &mut Emit<'_>, op: &Op) {
    slots::get(e, op.d);
    slots::get(e, op.b);
    slots::get(e, op.c);
    e.op(I64_MUL);
    accumulate(e, op.e != 0);
    mask(e, ALL_ONES.wrapping_shr(u32::from(op.f)));
    slots::set(e, op.a);
}

fn maddl(e: &mut Emit<'_>, op: &Op) {
    slots::get(e, op.d);
    for slot in [op.b, op.c] {
        lo32(e, slot);
        e.op(if op.f != 0 { I64_EXT_S } else { I64_EXT_U });
    }
    e.op(I64_MUL);
    accumulate(e, op.e != 0);
    slots::set(e, op.a);
}

fn mulh(e: &mut Emit<'_>, op: &Op) {
    mulhu(e, op.b, op.c);
    if op.kind == Kind::Smulh {
        mul_correction(e, op.b, op.c);
        mul_correction(e, op.c, op.b);
    }
    slots::set(e, op.a);
}

fn udiv(e: &mut Emit<'_>, op: &Op) {
    let m = ALL_ONES.wrapping_shr(u32::from(op.d));
    slots::get(e, op.c);
    mask(e, m);
    e.tee(T0);
    e.op(I64_EQZ);
    e.open(IF, I64_T);
    e.k64(0);
    e.op(ELSE);
    slots::get(e, op.b);
    mask(e, m);
    e.get(T0);
    e.op(I64_DIV_U);
    e.close();
    slots::set(e, op.a);
}

fn sdiv_wide(e: &mut Emit<'_>, op: &Op) {
    slots::get(e, op.c);
    e.tee(T0);
    e.k64(ALL_ONES);
    e.op(I64_EQ);
    e.open(IF, I64_T);
    e.k64(0);
    slots::get(e, op.b);
    e.op(I64_SUB);
    e.op(ELSE);
    e.get(T0);
    e.op(I64_EQZ);
    e.open(IF, I64_T);
    e.k64(0);
    e.op(ELSE);
    slots::get(e, op.b);
    e.get(T0);
    e.op(I64_DIV_S);
    e.close();
    e.close();
}

fn sdiv_narrow(e: &mut Emit<'_>, op: &Op) {
    lo32(e, op.c);
    e.op(I64_EXT_S);
    e.tee(T0);
    e.k64(ALL_ONES);
    e.op(I64_EQ);
    e.open(IF, I32_T);
    e.k32(0);
    lo32(e, op.b);
    e.op(I32_SUB);
    e.op(ELSE);
    e.get(T0);
    e.op(I64_EQZ);
    e.open(IF, I32_T);
    e.k32(0);
    e.op(ELSE);
    lo32(e, op.b);
    e.get(T0);
    e.op(I32_WRAP);
    e.op(I32_DIV_S);
    e.close();
    e.close();
    e.op(I64_EXT_U);
}

fn sdiv(e: &mut Emit<'_>, op: &Op) {
    if op.d == 0 {
        sdiv_wide(e, op);
    } else {
        sdiv_narrow(e, op);
    }
    slots::set(e, op.a);
}

fn reverse(e: &mut Emit<'_>, op: &Op) {
    let wide = op.e != 0;
    slots::get(e, op.b);
    e.set(T0);
    if op.d == REV_RBIT {
        for step in SWAP_STEPS {
            swap(e, T0, step);
        }
    }
    swap(e, T0, BYTE_SWAP);
    if op.d != REV_16 {
        swap(e, T0, HALF_SWAP);
    }
    e.get(T0);
    if wide {
        mask(e, LOW_WORD_MASK);
    } else if op.d == REV_RBIT || op.d == REV_64 {
        e.k64(HALF_SHIFT);
        e.op(I64_ROTR);
    }
}

fn count_leading_zeros(e: &mut Emit<'_>, op: &Op) {
    if op.e != 0 {
        lo32(e, op.b);
        e.op(I32_CLZ);
        e.op(I64_EXT_U);
    } else {
        slots::get(e, op.b);
        e.op(I64_CLZ);
    }
}

fn count_leading_sign_bits(e: &mut Emit<'_>, op: &Op) {
    let amount = if op.e != 0 { HALF_SHIFT } else { 0 };
    slots::get(e, op.b);
    shift(e, I64_SHL, amount);
    e.tee(T0);
    e.get(T0);
    e.k64(1);
    e.op(I64_SHL);
    e.op(I64_XOR);
    e.k64(1_u64.wrapping_shl(u32::try_from(amount).unwrap_or_default()));
    e.op(I64_OR);
    e.op(I64_CLZ);
}

fn rev1(e: &mut Emit<'_>, op: &Op) {
    match op.d {
        REV_CLZ => count_leading_zeros(e, op),
        REV_CLS => count_leading_sign_bits(e, op),
        REV_RBIT | REV_16 | REV_32 | REV_64 => reverse(e, op),
        _ => {}
    }
    slots::set(e, op.a);
}

pub fn emit(e: &mut Emit<'_>, op: &Op, _at: &At<'_>) {
    match op.kind {
        Kind::Ubfm => ubfm(e, op),
        Kind::Sbfm => sbfm(e, op),
        Kind::Bfm => bfm(e, op),
        Kind::Extr => extr(e, op),
        Kind::Lslv | Kind::Lsrv | Kind::Asrv | Kind::Rorv => variable_shift(e, op),
        Kind::Madd => madd(e, op),
        Kind::Maddl => maddl(e, op),
        Kind::Umulh | Kind::Smulh => mulh(e, op),
        Kind::Udiv => udiv(e, op),
        Kind::Sdiv => sdiv(e, op),
        Kind::Rev1 => rev1(e, op),
        _ => {}
    }
}
