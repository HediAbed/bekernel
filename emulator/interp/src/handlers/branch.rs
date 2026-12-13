#![expect(clippy::inline_always)]

use crate::addr::{conditional_target, followed_link};
use crate::fields::{FIELD_A, FIELD_B, FIELD_D, FIELD_E, aux, byte, count, general, mask_taken, ones_from};
use crate::guest::Guest;
use crate::pass::{Cx, Next};
use kwemu_state::LINK_REGISTER;

#[inline(always)]
fn cond_taken<G: Guest>(cx: &Cx<'_, G>, w: u64) -> bool {
    mask_taken(aux(w), cx.regs.nzcv)
}

#[inline(always)]
fn zero_taken<G: Guest>(cx: &mut Cx<'_, G>, w: u64) -> bool {
    let value = general(cx.regs.slots(), w, FIELD_A) & ones_from(count(w, FIELD_E));
    (value == 0) != (byte(w, FIELD_D) != 0)
}

#[inline(always)]
fn bit_taken<G: Guest>(cx: &mut Cx<'_, G>, w: u64) -> bool {
    (general(cx.regs.slots(), w, FIELD_A).wrapping_shr(count(w, FIELD_D)) & 1) == byte(w, FIELD_E)
}

#[inline(always)]
fn terminate<G: Guest>(cx: &mut Cx<'_, G>, taken: bool, imm: u64) -> Next {
    cx.regs.pc = conditional_target(taken, imm, cx.end_pc);
    Next::Done
}

#[inline(always)]
fn side_exit<G: Guest>(cx: &mut Cx<'_, G>, taken: bool, imm: u64) -> Next {
    if !taken {
        return Next::Cont;
    }
    cx.regs.pc = imm;
    Next::Side
}

#[inline(always)]
pub fn bcond<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let taken = cond_taken(cx, w);
    terminate(cx, taken, imm)
}

#[inline(always)]
pub fn cbz<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let taken = zero_taken(cx, w);
    terminate(cx, taken, imm)
}

#[inline(always)]
pub fn tbz<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let taken = bit_taken(cx, w);
    terminate(cx, taken, imm)
}

#[inline(always)]
pub fn bcond_x<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let taken = cond_taken(cx, w);
    side_exit(cx, taken, imm)
}

#[inline(always)]
pub fn cbz_x<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let taken = zero_taken(cx, w);
    side_exit(cx, taken, imm)
}

#[inline(always)]
pub fn tbz_x<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let taken = bit_taken(cx, w);
    side_exit(cx, taken, imm)
}

#[inline(always)]
pub fn b_f<G: Guest>(_cx: &mut Cx<'_, G>, _w: u64, _imm: u64) -> Next {
    Next::Cont
}

#[inline(always)]
pub fn bl_f<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    cx.regs.x[LINK_REGISTER] = followed_link(imm, w);
    Next::Cont
}

#[inline(always)]
pub fn b<G: Guest>(cx: &mut Cx<'_, G>, _w: u64, imm: u64) -> Next {
    cx.regs.pc = imm;
    Next::Done
}

#[inline(always)]
pub fn bl<G: Guest>(cx: &mut Cx<'_, G>, _w: u64, imm: u64) -> Next {
    cx.regs.x[LINK_REGISTER] = cx.end_pc;
    cx.regs.pc = imm;
    Next::Done
}

#[inline(always)]
pub fn br<G: Guest>(cx: &mut Cx<'_, G>, w: u64, _imm: u64) -> Next {
    cx.regs.pc = general(cx.regs.slots(), w, FIELD_B);
    Next::Done
}

#[inline(always)]
pub fn blr<G: Guest>(cx: &mut Cx<'_, G>, w: u64, _imm: u64) -> Next {
    let target = general(cx.regs.slots(), w, FIELD_B);
    cx.regs.x[LINK_REGISTER] = cx.end_pc;
    cx.regs.pc = target;
    Next::Done
}

#[inline(always)]
pub fn goto<G: Guest>(cx: &mut Cx<'_, G>, _w: u64, imm: u64) -> Next {
    cx.regs.pc = imm;
    Next::Done
}
