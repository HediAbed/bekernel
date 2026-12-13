#![expect(clippy::inline_always, clippy::cast_possible_truncation)]

use kwemu_state::abi::SLOT_COUNT;
use kwemu_state::frame::{GENERAL_SLOT_MASK, vector_half_index};

pub type Slots = [u64; SLOT_COUNT];

pub const FIELD_A: u32 = 1;
pub const FIELD_B: u32 = 2;
pub const FIELD_C: u32 = 3;
pub const FIELD_D: u32 = 4;
pub const FIELD_E: u32 = 5;
pub const FIELD_F: u32 = 6;
pub const FIELD_G: u32 = 7;

const FIELD_BITS: u32 = 8;
const FIELD_MASK: u64 = 0xff;
const AUX_SHIFT: u32 = FIELD_D * FIELD_BITS;

pub const HALF_WORD_MASK: u64 = 0xffff;
pub const FLAG_SHIFT: u32 = 28;
pub const NIBBLE_MASK: u64 = 0xf;
pub const WIDE_FORM_SHIFT: u32 = 5;
pub const NARROW_BIT: u64 = 8;
pub const NARROW_FORM_FLAG: u64 = 32;
pub const NARROW_SCALE: u32 = 2;
pub const SHIFT_COUNT_MASK: u64 = 63;
pub const NARROW_COUNT_SCALE: u32 = 5;
pub const HALF_IMMEDIATE_SHIFT: u32 = 40;
pub const PAGE_OFFSET_MASK: u64 = 0xfff;
pub const CARRY_SHIFT: u32 = 29;

#[inline(always)]
#[must_use]
pub const fn kind_of(w: u64) -> u8 {
    w as u8
}

#[inline(always)]
#[must_use]
pub const fn byte(w: u64, field: u32) -> u64 {
    (w >> (FIELD_BITS * field)) & FIELD_MASK
}

#[inline(always)]
#[must_use]
pub const fn count(w: u64, field: u32) -> u32 {
    (w >> (FIELD_BITS * field)) as u32
}

#[inline(always)]
#[must_use]
pub const fn amount_of(value: u64) -> u32 {
    value as u32
}

#[inline(always)]
#[must_use]
pub const fn amount(w: u64, field: u32) -> u32 {
    (byte(w, field) & SHIFT_COUNT_MASK) as u32
}

#[inline(always)]
#[must_use]
pub const fn aux(w: u64) -> u64 {
    w >> AUX_SHIFT
}

#[inline(always)]
#[must_use]
pub const fn all(value: u64) -> u64 {
    0_u64.wrapping_sub(value)
}

#[inline(always)]
#[must_use]
pub const fn ones_from(shift: u32) -> u64 {
    u64::MAX.wrapping_shr(shift)
}

#[inline(always)]
#[must_use]
pub const fn narrow_shift(g: u64) -> u32 {
    ((g & NARROW_BIT) << NARROW_SCALE) as u32
}

#[inline(always)]
#[must_use]
pub const fn general_index(w: u64, field: u32) -> usize {
    (byte(w, field) as usize) & GENERAL_SLOT_MASK
}

#[inline(always)]
#[must_use]
pub fn general(slots: &Slots, w: u64, field: u32) -> u64 {
    slots[general_index(w, field)]
}

#[inline(always)]
pub fn set_general(slots: &mut Slots, w: u64, field: u32, value: u64) {
    slots[general_index(w, field)] = value;
}

#[inline(always)]
#[must_use]
pub fn any_slot(slots: &Slots, w: u64, field: u32) -> u64 {
    slots[byte(w, field) as usize]
}

#[inline(always)]
#[must_use]
pub const fn half_index(w: u64, field: u32) -> usize {
    vector_half_index(byte(w, field) as u8)
}

#[inline(always)]
#[must_use]
pub const fn next_half_index(w: u64, field: u32) -> usize {
    vector_half_index((byte(w, field) as u8).wrapping_add(1))
}

#[inline(always)]
#[must_use]
pub const fn flags_of(nzcv: u32) -> u32 {
    nzcv >> FLAG_SHIFT
}

#[inline(always)]
#[must_use]
pub const fn mask_taken(mask: u64, nzcv: u32) -> bool {
    mask.wrapping_shr(flags_of(nzcv)) & 1 != 0
}
