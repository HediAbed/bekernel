use kwemu_state::field::{Bit, Field, RD, RM, RN, low_byte};

use super::kind::{Kind, LANE_BYTES, V};
use super::opcode::{ByLane, NONE, Widening};

pub const Q: Bit = Bit::new(30);
pub const U: Bit = Bit::new(29);
pub const SIZE: Field = Field::new(23, 22);
pub const SIZE_MASK: u8 = 3;
pub const SELECTOR_MASK: usize = 3;
pub const UNSIGNED_ROW_STEP: usize = 2;
pub const LANE_BYTES_U8: u8 = 16;
pub const SECOND_SOURCE_BASE: u8 = LANE_BYTES_U8;

pub fn flag(set: bool) -> u8 {
    u8::from(set)
}

pub fn field_u8(field: Field, raw: u32) -> u8 {
    low_byte(field.get(raw))
}

pub fn regs3(raw: u32, k: Kind) -> V {
    V {
        d: low_byte(RD.get(raw)),
        n: low_byte(RN.get(raw)),
        m: low_byte(RM.get(raw)),
        q: Q.is_set(raw),
        size: low_byte(SIZE.get(raw)),
        ..V::new(k)
    }
}

pub fn pick(table: &ByLane, size: u8) -> u32 {
    table[usize::from(size & SIZE_MASK)]
}

pub fn pick_wide(table: &Widening, size: u8, row: usize) -> u32 {
    match table.get(usize::from(size)) {
        Some(entries) => entries[row & SELECTOR_MASK],
        None => NONE,
    }
}

pub fn extension_row(q: bool, unsigned: bool) -> usize {
    usize::from(q).wrapping_add(usize::from(unsigned).wrapping_mul(UNSIGNED_ROW_STEP))
}

pub fn broadcast_lanes(index: u8, element_bytes: u8) -> [u8; LANE_BYTES] {
    let mut lanes = [0; LANE_BYTES];
    let mut position = 0;
    while position < LANE_BYTES_U8 {
        lanes[usize::from(position)] =
            index.wrapping_mul(element_bytes).wrapping_add(position % element_bytes);
        position = position.wrapping_add(1);
    }
    lanes
}

const FP_KEY_U_SHIFT: u32 = 6;
const FP_KEY_A_SHIFT: u32 = 5;

pub const fn fp_key(unsigned: u32, a: u32, opcode: u32) -> u32 {
    (unsigned << FP_KEY_U_SHIFT) | (a << FP_KEY_A_SHIFT) | opcode
}
