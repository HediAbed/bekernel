use kwemu_state::field::Field;

use super::fields::{RN, RT, SF};
use crate::word::Word;

const BRANCH_LINK: Field = Field::new(31, 31);
const BRANCH_CONDITION: Field = Field::new(3, 0);
const BRANCH_OFFSET: Field = Field::new(25, 0);
const CONDITIONAL_OFFSET: Field = Field::new(23, 5);
const COMPARE_NONZERO: Field = Field::new(24, 24);
const TEST_BIT_HIGH: Field = Field::new(31, 31);
const TEST_BIT_LOW: Field = Field::new(23, 19);
const TEST_OFFSET: Field = Field::new(18, 5);
const BRANCH_REGISTER_KIND: Field = Field::new(22, 21);
const EXCEPTION_IMMEDIATE: Field = Field::new(20, 5);

const BRANCH_IMMEDIATE: u32 = 0x1400_0000;
const BRANCH_CONDITIONAL: u32 = 0x5400_0000;
const COMPARE_BRANCH: u32 = 0x3400_0000;
const TEST_BRANCH: u32 = 0x3600_0000;
const BRANCH_REGISTER: u32 = 0xd61f_0000;
const SUPERVISOR_CALL: u32 = 0xd400_0001;
const BREAKPOINT: u32 = 0xd420_0000;
const TEST_BIT_HIGH_SHIFT: u32 = 5;
const TEST_BIT_LOW_MASK: u32 = (1 << TEST_BIT_HIGH_SHIFT) - 1;

pub const KIND_BR: u32 = 0;
pub const KIND_BLR: u32 = 1;
pub const KIND_RET: u32 = 2;

#[must_use]
pub fn branch(link: bool, words: i64) -> u32 {
    Word::new(BRANCH_IMMEDIATE).with(BRANCH_LINK, u32::from(link)).with_signed(BRANCH_OFFSET, words).bits()
}

#[must_use]
pub fn branch_condition(condition: u32, words: i64) -> u32 {
    Word::new(BRANCH_CONDITIONAL)
        .with_signed(CONDITIONAL_OFFSET, words)
        .with(BRANCH_CONDITION, condition)
        .bits()
}

#[must_use]
pub fn compare_branch(width64: bool, nonzero: bool, words: i64, rt: u32) -> u32 {
    Word::new(COMPARE_BRANCH)
        .with(SF, u32::from(width64))
        .with(COMPARE_NONZERO, u32::from(nonzero))
        .with_signed(CONDITIONAL_OFFSET, words)
        .with(RT, rt)
        .bits()
}

#[must_use]
pub fn test_branch(nonzero: bool, bit: u32, words: i64, rt: u32) -> u32 {
    Word::new(TEST_BRANCH)
        .with(TEST_BIT_HIGH, bit >> TEST_BIT_HIGH_SHIFT)
        .with(COMPARE_NONZERO, u32::from(nonzero))
        .with(TEST_BIT_LOW, bit & TEST_BIT_LOW_MASK)
        .with_signed(TEST_OFFSET, words)
        .with(RT, rt)
        .bits()
}

#[must_use]
pub fn branch_register(kind: u32, rn: u32) -> u32 {
    Word::new(BRANCH_REGISTER).with(BRANCH_REGISTER_KIND, kind).with(RN, rn).bits()
}

#[must_use]
pub fn supervisor_call(immediate: u32) -> u32 {
    Word::new(SUPERVISOR_CALL).with(EXCEPTION_IMMEDIATE, immediate).bits()
}

#[must_use]
pub fn breakpoint(immediate: u32) -> u32 {
    Word::new(BREAKPOINT).with(EXCEPTION_IMMEDIATE, immediate).bits()
}
