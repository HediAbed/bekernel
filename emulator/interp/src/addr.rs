#![expect(clippy::inline_always)]

use kwemu_state::INSTRUCTION_BYTES;
use kwemu_state::layout::kinds as k;

use crate::fields::{HALF_WORD_MASK, PAGE_OFFSET_MASK, aux, kind_of};

#[inline(always)]
#[must_use]
pub const fn followed_link(imm: u64, w: u64) -> u64 {
    (imm & !PAGE_OFFSET_MASK).wrapping_add(aux(w) & HALF_WORD_MASK)
}

#[inline(always)]
#[must_use]
pub const fn conditional_target(taken: bool, imm: u64, end_pc: u64) -> u64 {
    if taken { imm } else { end_pc }
}

#[inline(always)]
#[must_use]
pub const fn returns_to_start(target: u64, block_pc: u64) -> bool {
    target == block_pc
}

#[inline(always)]
#[must_use]
pub const fn next_pc(w: u64, imm: u64, pc: u64) -> u64 {
    let kind = kind_of(w);
    if kind == k::B_F || kind == k::BL_F { imm } else { pc.wrapping_add(INSTRUCTION_BYTES) }
}
