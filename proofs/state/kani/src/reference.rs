use crate::field::{DOUBLE_WORD_BITS, WORD_BITS};

const IMMS_MASK: u32 = 0x3f;
const IMMS_BITS: u32 = 6;

fn highest_set_bit(value: u32) -> Option<u32> {
    let mut position = WORD_BITS - 1;
    loop {
        if (value >> position) & 1 == 1 {
            return Some(position);
        }
        if position == 0 {
            return None;
        }
        position -= 1;
    }
}

pub fn logical_immediate(n: u32, stop: u32, rotation: u32, datasize: u32) -> Option<u64> {
    let length = highest_set_bit((n << IMMS_BITS) | (!stop & IMMS_MASK))?;
    if length < 1 {
        return None;
    }
    let element_size = 1_u32 << length;
    let levels = element_size - 1;
    if element_size > datasize || stop & levels == levels {
        return None;
    }
    let run = (stop & levels) + 1;
    let turn = rotation & levels;
    let mut mask = 0_u64;
    for bit in 0..datasize.min(DOUBLE_WORD_BITS) {
        if (bit % element_size + turn) % element_size < run {
            mask |= 1 << bit;
        }
    }
    Some(mask)
}

pub fn sign_extend(value: u64, width: u32) -> u64 {
    let low_bits = if width >= DOUBLE_WORD_BITS { u64::MAX } else { (1_u64 << width) - 1 };
    let kept = value & low_bits;
    if (kept >> (width - 1)) & 1 == 1 { kept | !low_bits } else { kept }
}
