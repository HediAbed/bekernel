pub const WORD_BITS: u32 = 32;
pub const DOUBLE_WORD_BITS: u32 = 64;
pub const BYTE_BITS: u32 = 8;
pub const LOW_WORD_MASK: u64 = 0xffff_ffff;

#[derive(Clone, Copy, Debug)]
pub struct Field {
    low: u32,
    width: u32,
}

impl Field {
    #[must_use]
    pub const fn new(high: u32, low: u32) -> Self {
        Self { low, width: high.wrapping_sub(low).wrapping_add(1) }
    }

    #[must_use]
    pub const fn get(self, word: u32) -> u32 {
        word.wrapping_shr(self.low) & u32::MAX.wrapping_shr(WORD_BITS.wrapping_sub(self.width))
    }

    #[must_use]
    pub const fn low(self) -> u32 {
        self.low
    }

    #[must_use]
    pub const fn width(self) -> u32 {
        self.width
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Bit(u32);

impl Bit {
    #[must_use]
    pub const fn new(position: u32) -> Self {
        Self(position)
    }

    #[must_use]
    pub const fn is_set(self, word: u32) -> bool {
        word.wrapping_shr(self.0) & 1 != 0
    }

    #[must_use]
    pub const fn value(self, word: u32) -> u32 {
        word.wrapping_shr(self.0) & 1
    }
}

pub const SF: Bit = Bit::new(31);
pub const OPC: Field = Field::new(30, 29);
pub const SUBTRACT: Bit = Bit::new(30);
pub const SETS_FLAGS: Bit = Bit::new(29);
pub const RD: Field = Field::new(4, 0);
pub const RT: Field = RD;
pub const RN: Field = Field::new(9, 5);
pub const RM: Field = Field::new(20, 16);
pub const RA: Field = Field::new(14, 10);
pub const RT2: Field = RA;
pub const VECTOR: Bit = Bit::new(26);
pub const EXTEND_OPTION: Field = Field::new(15, 13);
pub const IMMR: Field = Field::new(21, 16);
pub const IMMS: Field = Field::new(15, 10);
pub const REGISTER_WIDTH: u32 = RD.width();

#[must_use]
pub const fn rd(word: u32) -> u32 {
    RD.get(word)
}

#[must_use]
pub const fn rn(word: u32) -> u32 {
    RN.get(word)
}

#[must_use]
pub const fn rm(word: u32) -> u32 {
    RM.get(word)
}

#[must_use]
pub const fn ra(word: u32) -> u32 {
    RA.get(word)
}

#[must_use]
pub const fn low_word(value: u64) -> u32 {
    let [first, second, third, fourth, ..] = value.to_le_bytes();
    u32::from_le_bytes([first, second, third, fourth])
}

#[must_use]
pub const fn low_double(value: u128) -> u64 {
    let [first, second, third, fourth, fifth, sixth, seventh, eighth, ..] = value.to_le_bytes();
    u64::from_le_bytes([first, second, third, fourth, fifth, sixth, seventh, eighth])
}

#[must_use]
pub const fn low_byte(value: u32) -> u8 {
    let [byte, ..] = value.to_le_bytes();
    byte
}

#[must_use]
pub const fn flag(set: bool, bit: u8) -> u8 {
    if set { bit } else { 0 }
}

#[must_use]
pub const fn sign_extend(value: u64, width: u32) -> u64 {
    let shift = DOUBLE_WORD_BITS.wrapping_sub(width);
    value.wrapping_shl(shift).cast_signed().wrapping_shr(shift).cast_unsigned()
}

#[must_use]
pub const fn ones(count: u32) -> u64 {
    if count >= DOUBLE_WORD_BITS { u64::MAX } else { 1_u64.wrapping_shl(count).wrapping_sub(1) }
}

#[must_use]
pub const fn zero_extend(value: u64, wide: bool) -> u64 {
    if wide { value } else { value & LOW_WORD_MASK }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALF_WORD_FIELD: Field = Field::new(23, 8);
    const SIGN_BIT_WIDTH: u32 = 9;
    const NEGATIVE_NINE_BITS: u64 = 0x1ff;
    const FIVE: u32 = 5;
    const WHOLE_WORD: Field = Field::new(31, 0);
    const REGISTER_WORD: u32 = 0x0003_24e1;

    #[test]
    fn extracts_an_inclusive_bit_range() {
        assert_eq!(HALF_WORD_FIELD.get(0x00ab_cd00), 0xabcd);
        assert_eq!(WHOLE_WORD.get(u32::MAX), u32::MAX);
        assert_eq!(Bit::new(FIVE).value(1 << FIVE), 1);
        assert!(!Bit::new(FIVE).is_set(!(1 << FIVE)));
    }

    #[test]
    fn names_the_register_fields_of_a_word() {
        assert_eq!(rd(REGISTER_WORD), 1);
        assert_eq!(rn(REGISTER_WORD), 0x07);
        assert_eq!(ra(REGISTER_WORD), 0x09);
        assert_eq!(rm(REGISTER_WORD), 3);
        assert_eq!(RN.low(), FIVE);
        assert_eq!(REGISTER_WIDTH, FIVE);
    }

    #[test]
    fn sign_extends_from_the_given_width() {
        assert_eq!(sign_extend(NEGATIVE_NINE_BITS, SIGN_BIT_WIDTH), u64::MAX);
        assert_eq!(sign_extend(NEGATIVE_NINE_BITS >> 1, SIGN_BIT_WIDTH), NEGATIVE_NINE_BITS >> 1);
        assert_eq!(sign_extend(1 << (DOUBLE_WORD_BITS - 1), DOUBLE_WORD_BITS), 1 << (DOUBLE_WORD_BITS - 1));
    }

    #[test]
    fn ones_covers_the_full_word() {
        assert_eq!(ones(0), 0);
        assert_eq!(ones(FIVE), 0x1f);
        assert_eq!(ones(DOUBLE_WORD_BITS), u64::MAX);
    }

    #[test]
    fn narrows_values_to_their_low_part() {
        assert_eq!(low_word(0x1122_3344_5566_7788), 0x5566_7788);
        assert_eq!(low_byte(0x1122_3344), 0x44);
        assert_eq!(flag(true, 4), 4);
        assert_eq!(flag(false, 4), 0);
        assert_eq!(zero_extend(u64::MAX, false), LOW_WORD_MASK);
        assert_eq!(zero_extend(u64::MAX, true), u64::MAX);
    }
}
