use kwemu_state::field::{RM as RM_FIELD, RN as RN_FIELD};

use crate::cases::{
    Choice, DESTINATION_REGISTERS, IMMEDIATE_12, IMMEDIATE_16, IMMEDIATE_19, INTEGER_PROFILE, PAIR_DESTINATION,
    PAIR_SOURCE, Pattern, Profile, REDUCED_STATES, SOURCE_REGISTERS, SPARSE_12, register_choice,
};

const GROUP_MASK: u32 = 0x1f00_0000;
const OP_GROUP_MASK: u32 = 0x1f80_0000;
const PC_RELATIVE: u32 = 0x1000_0000;
const ADD_SUB: u32 = 0x1100_0000;
const ADD_SUB_TAGS: u32 = 0x1180_0000;
const LOGICAL: u32 = 0x1200_0000;
const MOVE_WIDE: u32 = 0x1280_0000;
const BITFIELD: u32 = 0x1300_0000;
const EXTRACT: u32 = 0x1380_0000;
const IMM_LOW: u32 = 10;
const IMM_HIGH_LOW: u32 = 5;
const IMM_LOW_LOW: u32 = 29;
const IMM_LOW_WIDTH: u32 = 2;
const IMM_HIGH_WIDTH: u32 = 19;
const IMM12_WIDTH: u32 = 12;
const IMM16_LOW: u32 = 5;
const IMM16_WIDTH: u32 = 16;
const IMM_LOW_VALUES: [u32; 4] = [0, 1, 2, 3];

const SOURCE: Choice = register_choice(RN_FIELD.low(), &PAIR_SOURCE);
const DESTINATION: Choice = register_choice(0, &PAIR_DESTINATION);
const WIDE_SOURCE: Choice = register_choice(RN_FIELD.low(), &SOURCE_REGISTERS);
const WIDE_DESTINATION: Choice = register_choice(0, &DESTINATION_REGISTERS);
const SECOND_SOURCE: Choice = register_choice(RM_FIELD.low(), &SOURCE_REGISTERS);

const PC_RELATIVE_CHOICES: [Choice; 3] = [
    Choice::new(IMM_LOW_LOW, IMM_LOW_WIDTH, &IMM_LOW_VALUES),
    Choice::new(IMM_HIGH_LOW, IMM_HIGH_WIDTH, &IMMEDIATE_19),
    WIDE_DESTINATION,
];
const ADD_SUB_CHOICES: [Choice; 3] =
    [Choice::new(IMM_LOW, IMM12_WIDTH, &IMMEDIATE_12), WIDE_SOURCE, WIDE_DESTINATION];
const ADD_SUB_TAGS_CHOICES: [Choice; 3] =
    [Choice::new(IMM_LOW, IMM12_WIDTH, &SPARSE_12), WIDE_SOURCE, WIDE_DESTINATION];
const BITMASK_CHOICES: [Choice; 2] = [SOURCE, DESTINATION];
const MOVE_WIDE_CHOICES: [Choice; 2] =
    [Choice::new(IMM16_LOW, IMM16_WIDTH, &IMMEDIATE_16), WIDE_DESTINATION];
const EXTRACT_CHOICES: [Choice; 3] = [SECOND_SOURCE, SOURCE, DESTINATION];

pub const PATTERNS: &[Pattern] = &[
    Pattern::new("pc relative", GROUP_MASK, PC_RELATIVE, &PC_RELATIVE_CHOICES),
    Pattern::new("add subtract immediate", OP_GROUP_MASK, ADD_SUB, &ADD_SUB_CHOICES),
    Pattern::new("add subtract immediate with tags", OP_GROUP_MASK, ADD_SUB_TAGS, &ADD_SUB_TAGS_CHOICES),
    Pattern::new("logical immediate", OP_GROUP_MASK, LOGICAL, &BITMASK_CHOICES).with_states(REDUCED_STATES),
    Pattern::new("move wide", OP_GROUP_MASK, MOVE_WIDE, &MOVE_WIDE_CHOICES),
    Pattern::new("bitfield", OP_GROUP_MASK, BITFIELD, &BITMASK_CHOICES).with_states(REDUCED_STATES),
    Pattern::new("extract", OP_GROUP_MASK, EXTRACT, &EXTRACT_CHOICES),
];

pub const PROFILE: Profile = INTEGER_PROFILE;
