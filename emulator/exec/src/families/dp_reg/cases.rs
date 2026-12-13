use kwemu_state::field::{REGISTER_WIDTH, RA as RA_FIELD, RM as RM_FIELD, RN as RN_FIELD};

use crate::cases::{Choice, INTEGER_PROFILE, PAIR_DESTINATION, PAIR_SOURCE, Pattern, Profile, REDUCED_STATES, register_choice};

const GROUP_MASK: u32 = 0x1f00_0000;
const SHIFT_CLASS_MASK: u32 = 0x1f20_0000;
const CLASS_MASK: u32 = 0x1fe0_0000;
const BIT30_CLASS_MASK: u32 = 0x5fe0_0000;
const LOGICAL: u32 = 0x0a00_0000;
const ADD_SUB_SHIFTED: u32 = 0x0b00_0000;
const ADD_SUB_EXTENDED: u32 = 0x0b20_0000;
const CARRY: u32 = 0x1a00_0000;
const COMPARE: u32 = 0x1a40_0000;
const SELECT: u32 = 0x1a80_0000;
const ONE_SOURCE: u32 = 0x5ac0_0000;
const TWO_SOURCE: u32 = 0x1ac0_0000;
const THREE_SOURCE: u32 = 0x1b00_0000;
const UNALLOCATED_CLASS: u32 = 0x1a00_0000;
const FIRST: [u32; 2] = PAIR_SOURCE;
const SECOND: [u32; 3] = [1, 2, 31];
const RESULT: [u32; 3] = [0, 1, 31];
const ADDEND: [u32; 4] = [0, 1, 2, 31];
const COMPARE_OPERAND: [u32; 4] = [1, 2, 31, 0x1f];
const RESERVED_OPERAND: [u32; 3] = [0, 1, 31];
const RESERVED_FIRST: [u32; 1] = [1];
const RESERVED_RESULT: [u32; 1] = [0];

const RN: Choice = register_choice(RN_FIELD.low(), &FIRST);
const RM: Choice = register_choice(RM_FIELD.low(), &SECOND);
const RD: Choice = register_choice(0, &RESULT);
const RD_PAIR: Choice = register_choice(0, &PAIR_DESTINATION);
const RA: Choice = Choice::new(RA_FIELD.low(), REGISTER_WIDTH, &ADDEND);
const COMPARE_RM: Choice = register_choice(RM_FIELD.low(), &COMPARE_OPERAND);
const RESERVED_RM: Choice = register_choice(RM_FIELD.low(), &RESERVED_OPERAND);
const RESERVED_RN: Choice = register_choice(RN_FIELD.low(), &RESERVED_FIRST);
const RESERVED_RD: Choice = register_choice(0, &RESERVED_RESULT);

const THREE_REGISTERS: [Choice; 3] = [RM, RN, RD];
const COMPARE_CHOICES: [Choice; 2] = [COMPARE_RM, RN];
const SELECT_CHOICES: [Choice; 3] = [RM, RN, RD_PAIR];
const ONE_SOURCE_CHOICES: [Choice; 2] = [RN, RD_PAIR];
const THREE_SOURCE_CHOICES: [Choice; 4] = [RM, RA, RN, RD_PAIR];
const RESERVED_CHOICES: [Choice; 3] = [RESERVED_RM, RESERVED_RN, RESERVED_RD];

pub const PATTERNS: &[Pattern] = &[
    Pattern::new("logical shifted register", GROUP_MASK, LOGICAL, &THREE_REGISTERS),
    Pattern::new("add subtract shifted register", SHIFT_CLASS_MASK, ADD_SUB_SHIFTED, &THREE_REGISTERS),
    Pattern::new("add subtract extended register", SHIFT_CLASS_MASK, ADD_SUB_EXTENDED, &THREE_REGISTERS),
    Pattern::new("add subtract with carry", CLASS_MASK, CARRY, &THREE_REGISTERS),
    Pattern::new("conditional compare", CLASS_MASK, COMPARE, &COMPARE_CHOICES).with_states(REDUCED_STATES),
    Pattern::new("conditional select", CLASS_MASK, SELECT, &SELECT_CHOICES),
    Pattern::new("one source", BIT30_CLASS_MASK, ONE_SOURCE, &ONE_SOURCE_CHOICES),
    Pattern::new("two source", BIT30_CLASS_MASK, TWO_SOURCE, &THREE_REGISTERS),
    Pattern::new("three source", GROUP_MASK, THREE_SOURCE, &THREE_SOURCE_CHOICES),
    Pattern::new("unallocated", GROUP_MASK, UNALLOCATED_CLASS, &RESERVED_CHOICES),
];

pub const PROFILE: Profile = INTEGER_PROFILE;
