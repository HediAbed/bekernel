use kwemu_state::field::RN as RN_FIELD;

use super::{
    COMPARE_MASK, COMPARE_VALUE, CONDITIONAL_MASK, CONDITIONAL_VALUE, EXCEPTION_MASK, EXCEPTION_VALUE,
    IMMEDIATE_MASK, IMMEDIATE_VALUE, REGISTER_MASK, REGISTER_VALUE, SYSTEM_MASK, SYSTEM_VALUE, TEST_VALUE,
};
use crate::cases::{
    Choice, IMMEDIATE_14, IMMEDIATE_19, IMMEDIATE_26, INTEGER_PROFILE, Pattern, Profile, REDUCED_STATES,
    register_choice,
};

const CONDITIONAL_RESERVED_MASK: u32 = 0xfe00_0000;
const UNALLOCATED_MASK: u32 = 0x1c00_0000;
const UNALLOCATED_CLASS: u32 = 0x1400_0000;
const IMM26_LOW: u32 = 0;
const IMM26_WIDTH: u32 = 26;
const IMM19_LOW: u32 = 5;
const IMM19_WIDTH: u32 = 19;
const IMM14_LOW: u32 = 5;
const IMM14_WIDTH: u32 = 14;
const IMM16_LOW: u32 = 5;
const IMM16_WIDTH: u32 = 16;
const RT_REGISTERS: [u32; 4] = [0, 1, 30, 31];
const IMM16_VALUES: [u32; 4] = [0, 1, 0xffff, 0x1234];
const OP2_VALUES: [u32; 4] = [0, 0x1f, 0x10, 1];
const OP3_VALUES: [u32; 3] = [0, 1, 0x3f];
const OP4_VALUES: [u32; 3] = [0, 1, 0x1f];
const WIDE_FIELD_VALUES: [u32; 3] = [0, 0x1f, 0x15];
const MIDDLE_FIELD_VALUES: [u32; 3] = [0, 0x3f, 0x2a];
const EDGE_REGISTERS: [u32; 2] = [0, 31];
const OP2_LOW: u32 = 16;
const OP3_LOW: u32 = 10;
const OP3_WIDTH: u32 = 6;
const WIDE_FIELD_WIDTH: u32 = 5;

const RT: Choice = register_choice(0, &RT_REGISTERS);
const RN: Choice = register_choice(RN_FIELD.low(), &RT_REGISTERS);

const IMMEDIATE_CHOICES: [Choice; 1] = [Choice::new(IMM26_LOW, IMM26_WIDTH, &IMMEDIATE_26)];
const COMPARE_CHOICES: [Choice; 2] = [Choice::new(IMM19_LOW, IMM19_WIDTH, &IMMEDIATE_19), RT];
const TEST_CHOICES: [Choice; 2] = [Choice::new(IMM14_LOW, IMM14_WIDTH, &IMMEDIATE_14), RT];
const CONDITIONAL_CHOICES: [Choice; 1] = [Choice::new(IMM19_LOW, IMM19_WIDTH, &IMMEDIATE_19)];
const EXCEPTION_CHOICES: [Choice; 1] = [Choice::new(IMM16_LOW, IMM16_WIDTH, &IMM16_VALUES)];
const SYSTEM_CHOICES: [Choice; 1] = [RT];
const REGISTER_CHOICES: [Choice; 4] = [
    Choice::new(OP2_LOW, WIDE_FIELD_WIDTH, &OP2_VALUES),
    Choice::new(OP3_LOW, OP3_WIDTH, &OP3_VALUES),
    RN,
    register_choice(0, &OP4_VALUES),
];
const UNALLOCATED_CHOICES: [Choice; 4] = [
    Choice::new(OP2_LOW, WIDE_FIELD_WIDTH, &WIDE_FIELD_VALUES),
    Choice::new(OP3_LOW, OP3_WIDTH, &MIDDLE_FIELD_VALUES),
    register_choice(RN_FIELD.low(), &EDGE_REGISTERS),
    register_choice(0, &EDGE_REGISTERS),
];

pub const PATTERNS: &[Pattern] = &[
    Pattern::new("branch immediate", IMMEDIATE_MASK, IMMEDIATE_VALUE, &IMMEDIATE_CHOICES),
    Pattern::new("compare and branch", COMPARE_MASK, COMPARE_VALUE, &COMPARE_CHOICES),
    Pattern::new("test and branch", COMPARE_MASK, TEST_VALUE, &TEST_CHOICES),
    Pattern::new("conditional branch", CONDITIONAL_MASK, CONDITIONAL_VALUE, &CONDITIONAL_CHOICES),
    Pattern::new("conditional branch reserved bits", CONDITIONAL_RESERVED_MASK, CONDITIONAL_VALUE, &CONDITIONAL_CHOICES),
    Pattern::new("exception generation", EXCEPTION_MASK, EXCEPTION_VALUE, &EXCEPTION_CHOICES),
    Pattern::new("system", SYSTEM_MASK, SYSTEM_VALUE, &SYSTEM_CHOICES).with_states(REDUCED_STATES),
    Pattern::new("branch register", REGISTER_MASK, REGISTER_VALUE, &REGISTER_CHOICES),
    Pattern::new("unallocated", UNALLOCATED_MASK, UNALLOCATED_CLASS, &UNALLOCATED_CHOICES),
];

pub const PROFILE: Profile = INTEGER_PROFILE;
