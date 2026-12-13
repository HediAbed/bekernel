use kwemu_exec::{Group, route};
use kwemu_state::field::{Bit, Field};

use super::common::{SIZE, regs3};
use super::kind::{Kind, V};
use super::long::{by_element, three_diff};
use super::misc::{across, misc};
use super::select::SIZE_D;
use super::shift::shift_imm;
use super::three_same::three_same;
use super::{crypto, memory, movement};

const SCALAR_FORM: Bit = Bit::new(28);
const U: Bit = Bit::new(29);
const ADDP_OPCODE: Field = Field::new(16, 12);
const ADDP_OPCODE_VALUE: u32 = 0b11011;
const SCALAR_THREE_SAME_MASK: u32 = 0xdf20_0400;
const SCALAR_THREE_SAME_VALUE: u32 = 0x5e20_0400;
const SCALAR_PAIR_MASK: u32 = 0xdf3e_0c00;
const SCALAR_PAIR_VALUE: u32 = 0x5e30_0800;
const SCALAR_SHIFT_MASK: u32 = 0xdf80_0400;
const SCALAR_SHIFT_VALUE: u32 = 0x5f00_0400;
const THREE_SAME_MASK: u32 = 0x9f20_0400;
const THREE_SAME_VALUE: u32 = 0x0e20_0400;
const ACROSS_MASK: u32 = 0x9f3e_0c00;
const ACROSS_VALUE: u32 = 0x0e30_0800;
const MISC_VALUE: u32 = 0x0e20_0800;
const THREE_DIFF_MASK: u32 = 0x9f20_0c00;
const THREE_DIFF_VALUE: u32 = 0x0e20_0000;
const SHIFT_MASK: u32 = 0x9f80_0400;
const SHIFT_VALUE: u32 = 0x0f00_0400;
const BY_ELEMENT_MASK: u32 = 0x9f00_0400;
const BY_ELEMENT_VALUE: u32 = 0x0f00_0000;

#[must_use]
pub fn decode(simd_ok: bool, raw: u32) -> Option<V> {
    if !simd_ok {
        return None;
    }
    match route(raw) {
        Group::SimdArith => arith(raw),
        Group::SimdMove => movement::decode(raw),
        Group::SimdLdst => memory::decode(raw),
        Group::Crypto => crypto::decode(raw),
        Group::Ldst => memory::pair(raw),
        _ => None,
    }
}

fn arith(raw: u32) -> Option<V> {
    if SCALAR_FORM.is_set(raw) { scalar(raw) } else { vector(raw) }
}

fn scalar(raw: u32) -> Option<V> {
    if raw & SCALAR_THREE_SAME_MASK == SCALAR_THREE_SAME_VALUE {
        return three_same(raw, true);
    }
    if raw & SCALAR_PAIR_MASK == SCALAR_PAIR_VALUE {
        return add_pair_scalar(raw);
    }
    if raw & SCALAR_SHIFT_MASK == SCALAR_SHIFT_VALUE {
        return shift_imm(raw, true);
    }
    None
}

fn add_pair_scalar(raw: u32) -> Option<V> {
    if ADDP_OPCODE.get(raw) != ADDP_OPCODE_VALUE || U.is_set(raw) || SIZE.get(raw) != u32::from(SIZE_D) {
        return None;
    }
    Some(regs3(raw, Kind::Paird))
}

fn vector(raw: u32) -> Option<V> {
    if raw & THREE_SAME_MASK == THREE_SAME_VALUE {
        return three_same(raw, false);
    }
    if raw & ACROSS_MASK == ACROSS_VALUE {
        return across(raw);
    }
    if raw & ACROSS_MASK == MISC_VALUE {
        return misc(raw);
    }
    if raw & THREE_DIFF_MASK == THREE_DIFF_VALUE {
        return three_diff(raw);
    }
    if raw & SHIFT_MASK == SHIFT_VALUE {
        return shift_imm(raw, false);
    }
    if raw & BY_ELEMENT_MASK == BY_ELEMENT_VALUE {
        return by_element(raw);
    }
    None
}
