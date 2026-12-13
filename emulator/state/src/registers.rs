use core::mem::{align_of, offset_of, size_of};

use crate::field::{low_double, zero_extend};

pub const GENERAL_COUNT: usize = 31;
pub const VECTOR_COUNT: usize = 32;
pub const ZERO_OR_STACK: u32 = 31;
pub const LINK_REGISTER: usize = 30;
pub const INSTRUCTION_BYTES: u64 = 4;
pub const VECTOR_SIZE: usize = 16;

const HALF_BITS: u32 = u64::BITS;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C, align(16))]
pub struct Vector {
    pub low: u64,
    pub high: u64,
}

impl Vector {
    pub const ZERO: Self = Self { low: 0, high: 0 };

    #[must_use]
    pub const fn new(low: u64, high: u64) -> Self {
        Self { low, high }
    }
}

impl From<u128> for Vector {
    fn from(value: u128) -> Self {
        Self { low: low_double(value), high: low_double(value.wrapping_shr(HALF_BITS)) }
    }
}

impl From<Vector> for u128 {
    fn from(vector: Vector) -> Self {
        Self::from(vector.low) | (Self::from(vector.high) << HALF_BITS)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C, align(16))]
pub struct Registers {
    pub x: [u64; GENERAL_COUNT],
    pub sp: u64,
    pub pc: u64,
    pub nzcv: u32,
    pub fpcr: u32,
    pub fpsr: u32,
    pub reserved: u32,
    pub tpidr_el0: u64,
    pub v: [Vector; VECTOR_COUNT],
}

const _: () = {
    use crate::layout::production::registers as spec;

    assert!(size_of::<Vector>() == VECTOR_SIZE);
    assert!(align_of::<Vector>() == spec::ALIGN);
    assert!(size_of::<Registers>() == spec::SIZE);
    assert!(align_of::<Registers>() == spec::ALIGN);
    assert!(offset_of!(Registers, x) == spec::offset::X);
    assert!(offset_of!(Registers, sp) == spec::offset::SP);
    assert!(offset_of!(Registers, pc) == spec::offset::PC);
    assert!(offset_of!(Registers, nzcv) == spec::offset::NZCV);
    assert!(offset_of!(Registers, fpcr) == spec::offset::FPCR);
    assert!(offset_of!(Registers, fpsr) == spec::offset::FPSR);
    assert!(offset_of!(Registers, reserved) == spec::offset::PAD);
    assert!(offset_of!(Registers, tpidr_el0) == spec::offset::TPIDR_EL0);
    assert!(offset_of!(Registers, v) == spec::offset::V);
    assert!(spec::offset::SP == GENERAL_COUNT * size_of::<u64>());
};

impl Registers {
    pub const ZERO: Self = Self {
        x: [0; GENERAL_COUNT],
        sp: 0,
        pc: 0,
        nzcv: 0,
        fpcr: 0,
        fpsr: 0,
        reserved: 0,
        tpidr_el0: 0,
        v: [Vector::ZERO; VECTOR_COUNT],
    };

    #[must_use]
    pub const fn xr(&self, number: u32) -> u64 {
        if number == ZERO_OR_STACK { 0 } else { self.x[number as usize] }
    }

    #[must_use]
    pub const fn wr(&self, number: u32) -> u32 {
        crate::field::low_word(self.xr(number))
    }

    #[must_use]
    pub const fn xsp(&self, number: u32) -> u64 {
        if number == ZERO_OR_STACK { self.sp } else { self.x[number as usize] }
    }

    #[must_use]
    pub const fn reg(&self, wide: bool, number: u32) -> u64 {
        zero_extend(self.xr(number), wide)
    }

    #[must_use]
    pub const fn reg_sp(&self, wide: bool, number: u32) -> u64 {
        zero_extend(self.xsp(number), wide)
    }

    pub const fn set_x(&mut self, number: u32, value: u64) {
        if number != ZERO_OR_STACK {
            self.x[number as usize] = value;
        }
    }

    pub const fn set_xsp(&mut self, number: u32, value: u64) {
        if number == ZERO_OR_STACK {
            self.sp = value;
        } else {
            self.x[number as usize] = value;
        }
    }

    pub const fn set_r(&mut self, wide: bool, number: u32, value: u64) {
        self.set_x(number, zero_extend(value, wide));
    }

    pub const fn set_r_sp(&mut self, wide: bool, number: u32, value: u64) {
        self.set_xsp(number, zero_extend(value, wide));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STACK: u64 = 0x7fff_0000;
    const WIDE_VALUE: u64 = 0xdead_beef_cafe_f00d;
    const LAST_GENERAL: u32 = 30;

    fn registers() -> Registers {
        let mut registers = Registers::ZERO;
        registers.sp = STACK;
        registers.x[LAST_GENERAL as usize] = WIDE_VALUE;
        registers
    }

    #[test]
    fn reads_register_31_as_zero_or_as_the_stack_pointer() {
        let registers = registers();
        assert_eq!(registers.xr(ZERO_OR_STACK), 0);
        assert_eq!(registers.wr(ZERO_OR_STACK), 0);
        assert_eq!(registers.xsp(ZERO_OR_STACK), STACK);
        assert_eq!(registers.reg(true, LAST_GENERAL), WIDE_VALUE);
        assert_eq!(registers.reg(false, LAST_GENERAL), WIDE_VALUE & crate::field::LOW_WORD_MASK);
        assert_eq!(registers.reg_sp(false, ZERO_OR_STACK), STACK);
    }

    #[test]
    fn a_vector_converts_to_and_from_the_128_bit_value() {
        let value = (0x1122_3344_5566_7788_u128 << 64) | 0x99aa_bbcc_ddee_ff00;
        let vector = Vector::from(value);
        assert_eq!(vector, Vector::new(0x99aa_bbcc_ddee_ff00, 0x1122_3344_5566_7788));
        assert_eq!(u128::from(vector), value);
        assert_eq!(Vector::from(u128::MAX), Vector::new(u64::MAX, u64::MAX));
    }

    #[test]
    fn writes_register_31_to_nowhere_or_to_the_stack_pointer() {
        let mut registers = registers();
        registers.set_x(ZERO_OR_STACK, WIDE_VALUE);
        assert_eq!(registers.sp, STACK);
        registers.set_xsp(ZERO_OR_STACK, WIDE_VALUE);
        assert_eq!(registers.sp, WIDE_VALUE);
        registers.set_r(false, 0, WIDE_VALUE);
        assert_eq!(registers.x[0], WIDE_VALUE & crate::field::LOW_WORD_MASK);
        registers.set_r_sp(false, ZERO_OR_STACK, WIDE_VALUE);
        assert_eq!(registers.sp, WIDE_VALUE & crate::field::LOW_WORD_MASK);
    }
}
