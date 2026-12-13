use kwemu_decode::{Kind, Op, pc_relative_target};
use kwemu_state::field::LOW_WORD_MASK;
use kwemu_state::frame::ZR_SLOT;

use crate::dispatch::{Family, family};
use crate::emit::Emit;
use crate::flags::{
    C_POSITION, FlagKind, L_FA, L_FB, L_FC, L_FR, N_MASK, NZCV_POSITION, SIGN_POSITION, WORD_SHIFT,
    Z_POSITION, carry_in, cond, produced,
};
use crate::locals::{L_NZCV, L_T};
use crate::placement::Placement;
use crate::slots;
use crate::usage::{At, Use, abc, rd, wr};
use crate::wasm::{
    I32_OR, I32_ROTR, I32_WRAP, I64_ADD, I64_AND, I64_EQZ, I64_EXT_U, I64_LT_U, I64_OR, I64_ROTR, I64_SHL,
    I64_SHR_S, I64_SHR_U, I64_SUB, I64_XOR, SELECT,
};

const ALL_ONES: u64 = u64::MAX;
const MOVK_HIGH_SHIFT: u32 = 8;
const SUB_BIT: u8 = 1;
const WRITE_BIT: u8 = 2;
const INVERT_BIT: u8 = 4;
const WIDE_BIT: u8 = 8;
const LOGIC_SELECTOR_MASK: u8 = 3;
const LOGIC_AND: u8 = 1;
const LOGIC_EOR: u8 = 2;
const ADC_SETS_FLAGS: u8 = 2;
const ADC_WRITES: u8 = 4;
const CSEL_INCREMENT: u64 = 1 << 16;
const CSEL_INVERT: u64 = 1 << 17;
const CSEL_WIDE: u64 = 1 << 18;
const CCMP_SUB: u64 = 1 << 20;
const CCMP_DEFAULT_SHIFT: u32 = 16;
const CCMP_DEFAULT_MASK: u64 = 15;
const CCMP_IMM_SHIFT: u32 = 24;
const CCMP_IMM_MASK: u64 = 31;
const MASK_LOW16: u64 = 0xffff;
const T_CARRY: u32 = L_T;
const T_A: u32 = L_T + 1;
const T_B: u32 = L_T + 2;
const T_SUM: u32 = L_T + 3;
const T_RESULT: u32 = L_T + 4;

#[must_use]
pub fn supported(op: &Op) -> bool {
    family(op.kind) == Family::Alu
}

#[must_use]
pub fn usage(op: &Op) -> Use {
    let flags = Use { flags_write: true, ..Use::default() };
    match op.kind {
        Kind::Movi => wr(op.a),
        Kind::Movk => rd(op.a).with(wr(op.a)),
        Kind::Mov | Kind::AddI | Kind::LogicI => rd(op.b).with(wr(op.a)),
        Kind::AddsI | Kind::AndsI => rd(op.b).with(wr(op.a)).with(flags),
        Kind::AddsubR | Kind::AddRr | Kind::LogicR | Kind::LogicRor => abc(op),
        Kind::AddsubsR | Kind::AddsRr | Kind::AndsR => abc(op).with(flags),
        Kind::Csel => abc(op).with(Use { flags_read: true, ..Use::default() }),
        Kind::Ccmp => {
            rd(op.b).with(rd(op.c)).with(Use { flags_read: true, flags_write: true, ..Use::default() })
        }
        Kind::Adc => {
            abc(op).with(Use { flags_read: true, flags_write: op.g & ADC_SETS_FLAGS != 0, ..Use::default() })
        }
        _ => Use::default(),
    }
}

fn op2(e: &mut Emit<'_>, slot: u8, s1: u8, s2: u8, mask: u64) {
    if slot == ZR_SLOT {
        return e.k64(0);
    }
    slots::get(e, slot);
    if s1 != 0 {
        e.k64(u64::from(s1));
        e.op(I64_SHL);
    }
    if s2 != 0 {
        e.k64(u64::from(s2));
        e.op(I64_SHR_S);
    }
    if mask != ALL_ONES {
        e.k64(mask);
        e.op(I64_AND);
    }
}

fn shl(e: &mut Emit<'_>, n: u64) {
    if n != 0 {
        e.k64(n);
        e.op(I64_SHL);
    }
}

fn shr_u(e: &mut Emit<'_>, n: u64) {
    if n != 0 {
        e.k64(n);
        e.op(I64_SHR_U);
    }
}

fn low32(e: &mut Emit<'_>, wide: bool) {
    if wide {
        e.k64(LOW_WORD_MASK);
        e.op(I64_AND);
    }
}

fn not(e: &mut Emit<'_>) {
    e.k64(ALL_ONES);
    e.op(I64_XOR);
}

fn logic_op(selector: u8) -> u8 {
    match selector & LOGIC_SELECTOR_MASK {
        LOGIC_AND => I64_AND,
        LOGIC_EOR => I64_XOR,
        _ => I64_OR,
    }
}

fn add_or_sub(subtract: bool) -> u8 {
    if subtract { I64_SUB } else { I64_ADD }
}

fn adds_flags(e: &mut Emit<'_>, at: &At<'_>, sub: bool, bk: Option<u64>, cw: u64, dst: u8, ccmp: Option<u8>) {
    if let Some(k) = bk {
        e.tee(L_FA);
        e.k64(if sub { k.wrapping_neg() } else { k });
        e.op(I64_ADD);
    } else {
        e.set(L_FB);
        e.tee(L_FA);
        e.get(L_FB);
        e.op(add_or_sub(sub));
    }
    if dst == ZR_SLOT {
        e.set(L_FR);
    } else {
        e.tee(L_FR);
        shr_u(e, cw);
        slots::set(e, dst);
    }
    let kind = if sub { FlagKind::Sub } else { FlagKind::Add };
    produced(e, at.k, at.self_loop, kind, bk, ccmp.is_some(), ccmp.unwrap_or_default());
}

fn logic_flags(e: &mut Emit<'_>, at: &At<'_>, cw: u64, dst: u8) {
    if dst != ZR_SLOT {
        e.tee(L_T);
        low32(e, cw != 0);
        slots::set(e, dst);
        e.get(L_T);
    }
    shl(e, cw);
    e.set(L_FR);
    produced(e, at.k, at.self_loop, FlagKind::Logic, None, false, 0);
}

fn ror(e: &mut Emit<'_>, slot: u8, n: u8, wide: bool) {
    if slot == ZR_SLOT {
        return e.k64(0);
    }
    slots::get(e, slot);
    if wide {
        e.op(I32_WRAP);
        e.k32(i32::from(n));
        e.op(I32_ROTR);
        e.op(I64_EXT_U);
    } else {
        e.k64(u64::from(n));
        e.op(I64_ROTR);
    }
}

fn movk(e: &mut Emit<'_>, op: &Op) {
    slots::get(e, op.a);
    e.k64(op.imm);
    e.op(I64_AND);
    let halfword = u64::from(op.e) | u64::from(op.f).wrapping_shl(MOVK_HIGH_SHIFT);
    e.k64(halfword.wrapping_shl(u32::from(op.d)));
    e.op(I64_OR);
    slots::set(e, op.a);
}

fn mov(e: &mut Emit<'_>, op: &Op) {
    slots::get(e, op.b);
    if op.imm != ALL_ONES {
        e.k64(op.imm);
        e.op(I64_AND);
    }
    slots::set(e, op.a);
}

fn mask_by_shift(e: &mut Emit<'_>, d: u8) {
    if d != 0 {
        e.k64(ALL_ONES.wrapping_shr(u32::from(d)));
        e.op(I64_AND);
    }
}

fn add_i(e: &mut Emit<'_>, op: &Op) {
    slots::get(e, op.b);
    e.k64(op.imm);
    e.op(I64_ADD);
    mask_by_shift(e, op.d);
    slots::set(e, op.a);
}

fn adds_i(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    let cw = u64::from(op.d);
    if e.x.alu.is_dead(at.k) {
        if op.f == 0 {
            return;
        }
        slots::get(e, op.b);
        e.k64(op.imm.wrapping_add(u64::from(op.e)).wrapping_shr(u32::from(op.d)));
        e.op(I64_ADD);
        low32(e, cw != 0);
        return slots::set(e, op.a);
    }
    let sub = op.e != 0;
    slots::get(e, op.b);
    shl(e, cw);
    let dst = if op.f != 0 { op.a } else { ZR_SLOT };
    adds_flags(e, at, sub, Some(if sub { !op.imm } else { op.imm }), cw, dst, None);
}

fn logic_i(e: &mut Emit<'_>, op: &Op) {
    slots::get(e, op.b);
    e.k64(op.imm);
    e.op(logic_op(op.e));
    mask_by_shift(e, op.d);
    slots::set(e, op.a);
}

fn ands_i(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    let dst = if op.f != 0 { op.a } else { ZR_SLOT };
    let dead = e.x.alu.is_dead(at.k);
    if dead && dst == ZR_SLOT {
        return;
    }
    slots::get(e, op.b);
    e.k64(op.imm);
    e.op(I64_AND);
    if dead {
        return slots::set(e, dst);
    }
    logic_flags(e, at, u64::from(op.d), dst);
}

fn second_operand(e: &mut Emit<'_>, op: &Op, plain: Kind) {
    if op.kind == plain {
        slots::get(e, op.c);
    } else {
        op2(e, op.c, op.d, op.e, op.imm);
    }
}

fn addsub_r(e: &mut Emit<'_>, op: &Op) {
    slots::get(e, op.b);
    second_operand(e, op, Kind::AddRr);
    e.op(add_or_sub(op.g & SUB_BIT != 0));
    low32(e, op.g & WIDE_BIT != 0);
    slots::set(e, op.a);
}

fn addsubs_r(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    let g = op.g;
    let cw = if g & WIDE_BIT != 0 { WORD_SHIFT } else { 0 };
    let sub = g & SUB_BIT != 0;
    let dst = if g & WRITE_BIT != 0 { op.a } else { ZR_SLOT };
    if e.x.alu.is_dead(at.k) {
        if dst == ZR_SLOT {
            return;
        }
        slots::get(e, op.b);
        second_operand(e, op, Kind::AddsRr);
        e.op(add_or_sub(sub));
        low32(e, cw != 0);
        return slots::set(e, dst);
    }
    slots::get(e, op.b);
    shl(e, cw);
    if op.c == ZR_SLOT {
        return adds_flags(e, at, sub, Some(0), cw, dst, None);
    }
    second_operand(e, op, Kind::AddsRr);
    shl(e, cw);
    adds_flags(e, at, sub, None, cw, dst, None);
}

fn logic_r(e: &mut Emit<'_>, op: &Op) {
    let g = op.g;
    let wide = g & WIDE_BIT != 0;
    slots::get(e, op.b);
    if op.kind == Kind::LogicR {
        op2(e, op.c, op.d, op.e, op.imm);
    } else {
        ror(e, op.c, op.d, wide);
    }
    if g & INVERT_BIT != 0 {
        not(e);
    }
    e.op(logic_op(g));
    low32(e, wide);
    slots::set(e, op.a);
}

fn ands_r(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    let g = op.g;
    let wide = g & WIDE_BIT != 0;
    let dst = if g & WRITE_BIT != 0 { op.a } else { ZR_SLOT };
    let dead = e.x.alu.is_dead(at.k);
    if dead && dst == ZR_SLOT {
        return;
    }
    slots::get(e, op.b);
    op2(e, op.c, op.d, op.e, op.imm);
    if g & INVERT_BIT != 0 {
        not(e);
    }
    e.op(I64_AND);
    if dead {
        low32(e, wide);
        return slots::set(e, dst);
    }
    logic_flags(e, at, if wide { WORD_SHIFT } else { 0 }, dst);
}

fn csel(e: &mut Emit<'_>, op: &Op) {
    slots::get(e, op.b);
    slots::get(e, op.c);
    if op.imm & CSEL_INVERT != 0 {
        not(e);
    }
    if op.imm & CSEL_INCREMENT != 0 {
        e.k64(1);
        e.op(I64_ADD);
    }
    cond(e, narrow16(op.imm));
    e.op(SELECT);
    low32(e, op.imm & CSEL_WIDE != 0);
    slots::set(e, op.a);
}

fn narrow16(value: u64) -> u16 {
    u16::try_from(value & MASK_LOW16).unwrap_or_default()
}

fn ccmp(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    if e.x.alu.is_dead(at.k) {
        return;
    }
    let cw = u64::from(op.d);
    let sub = op.imm & CCMP_SUB != 0;
    let imm5 = op.imm.wrapping_shr(CCMP_IMM_SHIFT) & CCMP_IMM_MASK;
    let def = u8::try_from(op.imm.wrapping_shr(CCMP_DEFAULT_SHIFT) & CCMP_DEFAULT_MASK).unwrap_or_default();
    cond(e, narrow16(op.imm));
    e.op(I64_EXT_U);
    e.set(L_FC);
    slots::get(e, op.b);
    shl(e, cw);
    if op.c == ZR_SLOT {
        return adds_flags(e, at, sub, Some(imm5.wrapping_shl(u32::from(op.d))), cw, ZR_SLOT, Some(def));
    }
    slots::get(e, op.c);
    if imm5 != 0 {
        e.k64(imm5);
        e.op(I64_ADD);
    }
    shl(e, cw);
    adds_flags(e, at, sub, None, cw, ZR_SLOT, Some(def));
}

fn adc(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    let g = op.g;
    let wide = g & WIDE_BIT != 0;
    let cw = if wide { WORD_SHIFT } else { 0 };
    let flags = g & ADC_SETS_FLAGS != 0 && !e.x.alu.is_dead(at.k);
    let write = g & ADC_WRITES != 0;
    if !flags && !write {
        return;
    }
    carry_in(e);
    e.op(I64_EXT_U);
    e.set(T_CARRY);
    if !flags {
        slots::get(e, op.b);
        slots::get(e, op.c);
        if g & SUB_BIT != 0 {
            not(e);
        }
        e.op(I64_ADD);
        e.get(T_CARRY);
        e.op(I64_ADD);
        low32(e, wide);
        return slots::set(e, op.a);
    }
    slots::get(e, op.b);
    shl(e, cw);
    e.set(T_A);
    slots::get(e, op.c);
    if g & SUB_BIT != 0 {
        not(e);
    }
    shl(e, cw);
    e.tee(T_B);
    e.get(T_A);
    e.op(I64_ADD);
    e.tee(T_SUM);
    e.get(T_CARRY);
    shl(e, cw);
    e.op(I64_ADD);
    e.set(T_RESULT);
    adc_flags(e);
    e.set(L_NZCV);
    produced(e, at.k, at.self_loop, FlagKind::Exact, None, false, 0);
    if write {
        e.get(T_RESULT);
        shr_u(e, cw);
        slots::set(e, op.a);
    }
}

fn adc_flags(e: &mut Emit<'_>) {
    e.get(T_RESULT);
    e.k64(WORD_SHIFT);
    e.op(I64_SHR_U);
    e.k64(N_MASK);
    e.op(I64_AND);
    e.get(T_RESULT);
    e.op(I64_EQZ);
    e.op(I64_EXT_U);
    e.k64(Z_POSITION);
    e.op(I64_SHL);
    e.op(I64_OR);
    e.get(T_SUM);
    e.get(T_A);
    e.op(I64_LT_U);
    e.get(T_RESULT);
    e.get(T_SUM);
    e.op(I64_LT_U);
    e.op(I32_OR);
    e.op(I64_EXT_U);
    e.k64(C_POSITION);
    e.op(I64_SHL);
    e.op(I64_OR);
    e.get(T_A);
    e.get(T_RESULT);
    e.op(I64_XOR);
    e.get(T_B);
    e.get(T_RESULT);
    e.op(I64_XOR);
    e.op(I64_AND);
    e.k64(SIGN_POSITION);
    e.op(I64_SHR_U);
    e.k64(NZCV_POSITION);
    e.op(I64_SHL);
    e.op(I64_OR);
}

fn movi(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    match pc_relative_target(at.word, at.pc) {
        Some(target) if e.placement != Placement::Absolute => Placement::pc(e, target),
        _ => e.k64(op.imm),
    }
}

pub fn emit(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    match op.kind {
        Kind::Movi => {
            movi(e, op, at);
            slots::set(e, op.a);
        }
        Kind::Movk => movk(e, op),
        Kind::Mov => mov(e, op),
        Kind::AddI => add_i(e, op),
        Kind::AddsI => adds_i(e, op, at),
        Kind::LogicI => logic_i(e, op),
        Kind::AndsI => ands_i(e, op, at),
        Kind::AddsubR | Kind::AddRr => addsub_r(e, op),
        Kind::AddsubsR | Kind::AddsRr => addsubs_r(e, op, at),
        Kind::LogicR | Kind::LogicRor => logic_r(e, op),
        Kind::AndsR => ands_r(e, op, at),
        Kind::Csel => csel(e, op),
        Kind::Ccmp => ccmp(e, op, at),
        Kind::Adc => adc(e, op, at),
        _ => {}
    }
}
