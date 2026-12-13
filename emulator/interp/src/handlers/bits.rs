#![expect(clippy::inline_always)]

use kwemu_state::arith::REGISTER_BITS;

use crate::fields::{
    FIELD_A, FIELD_B, FIELD_C, FIELD_D, FIELD_E, FIELD_F, FIELD_G, NARROW_COUNT_SCALE, SHIFT_COUNT_MASK,
    amount, amount_of, count, general, ones_from, set_general,
};
use crate::guest::Guest;
use crate::pass::{Cx, Next};

#[inline(always)]
pub fn ubfm<G: Guest>(cx: &mut Cx<'_, G>, w: u64, _imm: u64) -> Next {
    let s = cx.regs.slots();
    let value = general(s, w, FIELD_B)
        .wrapping_shl(count(w, FIELD_D))
        .wrapping_shr(count(w, FIELD_E))
        .wrapping_shl(count(w, FIELD_F));
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(always)]
pub fn sbfm<G: Guest>(cx: &mut Cx<'_, G>, w: u64, _imm: u64) -> Next {
    let s = cx.regs.slots();
    let signed = general(s, w, FIELD_B).wrapping_shl(count(w, FIELD_D)).cast_signed();
    let value = signed.wrapping_shr(count(w, FIELD_E)).cast_unsigned().wrapping_shl(count(w, FIELD_F))
        & ones_from(count(w, FIELD_G));
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(always)]
pub fn bfm<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let s = cx.regs.slots();
    let field = general(s, w, FIELD_B)
        .wrapping_shl(count(w, FIELD_D))
        .wrapping_shr(count(w, FIELD_E))
        .wrapping_shl(count(w, FIELD_F));
    let value = ((general(s, w, FIELD_A) & !imm) | field) & ones_from(count(w, FIELD_G));
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(always)]
pub fn extr<G: Guest>(cx: &mut Cx<'_, G>, w: u64, _imm: u64) -> Next {
    let s = cx.regs.slots();
    let lsb = amount(w, FIELD_D);
    let cw = count(w, FIELD_E);
    let m = ones_from(cw);
    let high = general(s, w, FIELD_B);
    let joined = (general(s, w, FIELD_C) & m) | (high.wrapping_shl(cw) & !m);
    let value = (joined.wrapping_shr(lsb) | high.wrapping_shl(REGISTER_BITS - lsb)) & m;
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(always)]
const fn shift_amount(count_register: u64, cw: u32) -> u32 {
    amount_of(count_register & (SHIFT_COUNT_MASK >> (cw >> NARROW_COUNT_SCALE)))
}

#[inline(always)]
pub fn lslv<G: Guest>(cx: &mut Cx<'_, G>, w: u64, _imm: u64) -> Next {
    let s = cx.regs.slots();
    let cw = count(w, FIELD_D);
    let amount = shift_amount(general(s, w, FIELD_C), cw);
    let value = general(s, w, FIELD_B).wrapping_shl(amount) & ones_from(cw);
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(always)]
pub fn lsrv<G: Guest>(cx: &mut Cx<'_, G>, w: u64, _imm: u64) -> Next {
    let s = cx.regs.slots();
    let cw = count(w, FIELD_D);
    let amount = shift_amount(general(s, w, FIELD_C), cw);
    let value = (general(s, w, FIELD_B) & ones_from(cw)).wrapping_shr(amount);
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(always)]
pub fn asrv<G: Guest>(cx: &mut Cx<'_, G>, w: u64, _imm: u64) -> Next {
    let s = cx.regs.slots();
    let cw = count(w, FIELD_D);
    let amount = shift_amount(general(s, w, FIELD_C), cw);
    let signed = general(s, w, FIELD_B).wrapping_shl(cw).cast_signed();
    let value = signed.wrapping_shr(amount.wrapping_add(cw)).cast_unsigned() & ones_from(cw);
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(always)]
pub fn rorv<G: Guest>(cx: &mut Cx<'_, G>, w: u64, _imm: u64) -> Next {
    let s = cx.regs.slots();
    let cw = count(w, FIELD_D);
    let m = ones_from(cw);
    let amount = shift_amount(general(s, w, FIELD_C), cw);
    let a = general(s, w, FIELD_B);
    let joined = (a & m) | (a.wrapping_shl(cw) & !m);
    set_general(s, w, FIELD_A, joined.rotate_right(amount) & m);
    Next::Cont
}
