use kwemu_state::field::{Field, low_word};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Word(u32);

impl Word {
    #[must_use]
    pub const fn new(base: u32) -> Self {
        Self(base)
    }

    #[must_use]
    pub const fn with(self, field: Field, value: u32) -> Self {
        let width = field.width();
        let mask = u32::MAX.wrapping_shr(u32::BITS.wrapping_sub(width));
        let cleared = self.0 & !mask.wrapping_shl(field.low());
        Self(cleared | (value & mask).wrapping_shl(field.low()))
    }

    #[must_use]
    pub const fn with_signed(self, field: Field, value: i64) -> Self {
        self.with(field, low_word(value.cast_unsigned()))
    }

    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }
}
