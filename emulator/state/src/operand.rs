use crate::field::{DOUBLE_WORD_BITS, WORD_BITS, ones};

pub const HALF_MASK: u64 = 0xffff;
const ELEMENT_DOUBLING: u32 = 2;
const LEVEL_BITS: u32 = 6;
const COMBINED_BITS: u32 = 7;
const COMBINED_LEADING_ZEROS_BASE: u32 = WORD_BITS - COMBINED_BITS;
const IMMS_MASK: u32 = 0x3f;
const N_SHIFT: u32 = 6;
const MIN_COMBINED: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BitMasks {
    pub wmask: u64,
    pub tmask: u64,
}

#[must_use]
pub const fn replicate(value: u64, element_bits: u32) -> u64 {
    if element_bits >= DOUBLE_WORD_BITS {
        return value;
    }
    let mut result = value & ones(element_bits);
    let mut width = element_bits;
    while width < DOUBLE_WORD_BITS {
        result |= result.wrapping_shl(width);
        width = width.wrapping_mul(ELEMENT_DOUBLING);
    }
    result
}

const fn rotate_element(value: u64, amount: u32, element_bits: u32) -> u64 {
    if amount == 0 {
        return value;
    }
    (value.wrapping_shr(amount) | value.wrapping_shl(element_bits.wrapping_sub(amount))) & ones(element_bits)
}

#[must_use]
pub const fn decode_bit_masks(
    n: u32,
    s_field: u32,
    r_field: u32,
    immediate: bool,
    datasize: u32,
) -> Option<BitMasks> {
    let combined = n.wrapping_shl(N_SHIFT) | (!s_field & IMMS_MASK);
    if combined <= MIN_COMBINED {
        return None;
    }
    let length = LEVEL_BITS.wrapping_add(COMBINED_LEADING_ZEROS_BASE).wrapping_sub(combined.leading_zeros());
    let element_bits = 1_u32.wrapping_shl(length);
    if element_bits > datasize {
        return None;
    }
    let levels = element_bits.wrapping_sub(1);
    if immediate && s_field & levels == levels {
        return None;
    }
    let selected = s_field & levels;
    let rotation = r_field & levels;
    let difference = selected.wrapping_sub(rotation) & levels;
    let welem = rotate_element(ones(selected.wrapping_add(1)), rotation, element_bits);
    let telem = ones(difference.wrapping_add(1));
    let datasize_mask = if datasize == DOUBLE_WORD_BITS { u64::MAX } else { crate::field::LOW_WORD_MASK };
    Some(BitMasks {
        wmask: replicate(welem, element_bits) & datasize_mask,
        tmask: replicate(telem, element_bits) & datasize_mask,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATTERN: u64 = 0x8000_0000_8000_00f1;
    const BYTE_BITS: u32 = 8;
    const HALF_BITS: u32 = 16;
    const WIDE_BITS: u32 = 64;
    const NARROW_BITS: u32 = 32;

    #[test]
    fn replicates_elements() {
        assert_eq!(replicate(0xab, BYTE_BITS), 0xabab_abab_abab_abab);
        assert_eq!(replicate(PATTERN, WIDE_BITS), PATTERN);
        assert_eq!(replicate(0x1_0003, HALF_BITS), 0x0003_0003_0003_0003);
    }

    #[test]
    fn decodes_the_architectural_bitmask_examples() {
        let masks = decode_bit_masks(1, 0, 0, true, WIDE_BITS);
        assert_eq!(masks.map(|masks| masks.wmask), Some(1));
        let masks = decode_bit_masks(0, 0x3c, 0, true, NARROW_BITS);
        assert_eq!(masks.map(|masks| masks.wmask), Some(0x5555_5555));
        assert_eq!(decode_bit_masks(1, 0x3f, 0, true, WIDE_BITS), None);
        assert_eq!(decode_bit_masks(1, 0, 0, true, NARROW_BITS), None);
        assert_eq!(decode_bit_masks(0, 0x3f, 0, false, WIDE_BITS), None);
        let field = decode_bit_masks(1, 0x3f, 4, false, WIDE_BITS);
        assert_eq!(field, Some(BitMasks { wmask: u64::MAX, tmask: ones(WIDE_BITS - 4) }));
    }
}
