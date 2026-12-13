use kwemu_state::field::{RA as RA_FIELD, RM as RM_FIELD, RN as RN_FIELD};

use super::edges::{DOUBLE_EDGES, HALF_EDGES, INTEGER_FLOAT_EDGES, SINGLE_EDGES};
use crate::cases::{
    Choice, INTEGER_EDGES, Pattern, Profile, REDUCED_STATES, Window, register_choice,
};

const THREE_SOURCE_MASK: u32 = 0x5f00_0000;
const TWO_REGISTER_CLASS_MASK: u32 = 0x5f20_0c00;
const FIXED_POINT_MASK: u32 = 0x5f20_0000;
const INTEGER_MASK: u32 = 0x5f20_fc00;
const ONE_SOURCE_MASK: u32 = 0x5f20_7c00;
const COMPARE_MASK: u32 = 0x5f20_3c00;
const IMMEDIATE_MASK: u32 = 0x5f20_1c00;
const SET_FLAGS_MASK: u32 = 0x7f00_0000;
const FIXED_POINT: u32 = 0x1e00_0000;
const INTEGER: u32 = 0x1e20_0000;
const ONE_SOURCE: u32 = 0x1e20_4000;
const COMPARE: u32 = 0x1e20_2000;
const IMMEDIATE: u32 = 0x1e20_1000;
const CONDITIONAL_COMPARE: u32 = 0x1e20_0400;
const TWO_SOURCE: u32 = 0x1e20_0800;
const SELECT: u32 = 0x1e20_0c00;
const RESERVED_FORM: u32 = 0x1e20_0000;
const THREE_SOURCE: u32 = 0x1f00_0000;
const SET_FLAGS_SCALAR: u32 = 0x3e00_0000;
const SET_FLAGS_THREE_SOURCE: u32 = 0x3f00_0000;
const SCALE_LOW: u32 = 10;
const SCALE_WIDTH: u32 = 6;
const IMM5_LOW: u32 = 5;
const IMM5_WIDTH: u32 = 5;
const TAIL_LOW: u32 = 10;
const TAIL_WIDTH: u32 = 11;
const FIRST_SOURCE: [u32; 3] = [1, 2, 31];
const SECOND_SOURCE: [u32; 3] = [1, 2, 31];
const THIRD_SOURCE: [u32; 3] = [0, 2, 31];
const DESTINATION: [u32; 4] = [0, 1, 2, 31];
const SCALES: [u32; 8] = [0, 1, 16, 31, 32, 33, 48, 63];
const IMMEDIATE_FIVE: [u32; 3] = [0, 1, 0x10];
const SET_FLAGS_TAILS: [u32; 6] = [0, 0x400, 0x7ff, 0x2a5, 0x555, 0x1c1];

const RN: Choice = register_choice(RN_FIELD.low(), &FIRST_SOURCE);
const RM: Choice = register_choice(RM_FIELD.low(), &SECOND_SOURCE);
const RA: Choice = register_choice(RA_FIELD.low(), &THIRD_SOURCE);
const RD: Choice = register_choice(0, &DESTINATION);
const SCALE: Choice = Choice::new(SCALE_LOW, SCALE_WIDTH, &SCALES);
const IMM5: Choice = Choice::new(IMM5_LOW, IMM5_WIDTH, &IMMEDIATE_FIVE);
const TAIL: Choice = Choice::new(TAIL_LOW, TAIL_WIDTH, &SET_FLAGS_TAILS);

const FIXED_POINT_CHOICES: [Choice; 3] = [SCALE, RN, RD];
const INTEGER_CHOICES: [Choice; 2] = [RN, RD];
const ONE_SOURCE_CHOICES: [Choice; 2] = [RN, RD];
const COMPARE_CHOICES: [Choice; 2] = [RM, RN];
const IMMEDIATE_CHOICES: [Choice; 2] = [IMM5, RD];
const CONDITIONAL_COMPARE_CHOICES: [Choice; 2] = [RM, RN];
const TWO_SOURCE_CHOICES: [Choice; 3] = [RM, RN, RD];
const THREE_SOURCE_CHOICES: [Choice; 4] = [RM, RA, RN, RD];
const SET_FLAGS_CHOICES: [Choice; 3] = [TAIL, RN, RD];
const RESERVED_FORM_CHOICES: [Choice; 3] = [RM, RN, RD];

pub const PATTERNS: &[Pattern] = &[
    Pattern::new("fixed point conversion", FIXED_POINT_MASK, FIXED_POINT, &FIXED_POINT_CHOICES)
        .with_states(REDUCED_STATES),
    Pattern::new("integer conversion and move", INTEGER_MASK, INTEGER, &INTEGER_CHOICES),
    Pattern::new("one source", ONE_SOURCE_MASK, ONE_SOURCE, &ONE_SOURCE_CHOICES),
    Pattern::new("compare", COMPARE_MASK, COMPARE, &COMPARE_CHOICES).with_states(REDUCED_STATES),
    Pattern::new("immediate", IMMEDIATE_MASK, IMMEDIATE, &IMMEDIATE_CHOICES).with_states(REDUCED_STATES),
    Pattern::new(
        "conditional compare",
        TWO_REGISTER_CLASS_MASK,
        CONDITIONAL_COMPARE,
        &CONDITIONAL_COMPARE_CHOICES,
    )
    .with_states(REDUCED_STATES),
    Pattern::new("two source", TWO_REGISTER_CLASS_MASK, TWO_SOURCE, &TWO_SOURCE_CHOICES),
    Pattern::new("select", TWO_REGISTER_CLASS_MASK, SELECT, &TWO_SOURCE_CHOICES),
    Pattern::new("reserved form", TWO_REGISTER_CLASS_MASK, RESERVED_FORM, &RESERVED_FORM_CHOICES)
        .with_states(REDUCED_STATES),
    Pattern::new("three source", THREE_SOURCE_MASK, THREE_SOURCE, &THREE_SOURCE_CHOICES),
    Pattern::new("flag setting scalar", SET_FLAGS_MASK, SET_FLAGS_SCALAR, &SET_FLAGS_CHOICES)
        .with_states(REDUCED_STATES),
    Pattern::new("flag setting three source", SET_FLAGS_MASK, SET_FLAGS_THREE_SOURCE, &SET_FLAGS_CHOICES)
        .with_states(REDUCED_STATES),
];

const INTEGER_EDGE_COUNT: usize = INTEGER_EDGES.len();
const FLOAT_EDGE_COUNT: usize = INTEGER_FLOAT_EDGES.len();
const VALUE_EDGE_COUNT: usize = INTEGER_EDGE_COUNT + FLOAT_EDGE_COUNT;

const fn value_edges() -> [u64; VALUE_EDGE_COUNT] {
    let mut edges = [0_u64; VALUE_EDGE_COUNT];
    let mut index = 0;
    while index < INTEGER_EDGE_COUNT {
        edges[index] = INTEGER_EDGES[index];
        index += 1;
    }
    let mut float = 0;
    while float < FLOAT_EDGE_COUNT {
        edges[INTEGER_EDGE_COUNT + float] = INTEGER_FLOAT_EDGES[float];
        float += 1;
    }
    edges
}

const VALUE_EDGES: [u64; VALUE_EDGE_COUNT] = value_edges();

const DOUBLE_COUNT: usize = DOUBLE_EDGES.len();
const SINGLE_COUNT: usize = SINGLE_EDGES.len();
const HALF_COUNT: usize = HALF_EDGES.len();
const LANE_COUNT: usize = DOUBLE_COUNT + SINGLE_COUNT + HALF_COUNT;
const SINGLE_HIGH_STRIDE: usize = 7;
const HALF_LANES: [(usize, u32); 3] = [(1, 16), (3, 32), (5, 48)];
const SINGLE_SHIFT: u32 = 32;

const fn lane_patterns() -> [u64; LANE_COUNT] {
    let mut lanes = [0_u64; LANE_COUNT];
    let mut index = 0;
    while index < DOUBLE_COUNT {
        lanes[index] = DOUBLE_EDGES[index];
        index += 1;
    }
    let mut single = 0;
    while single < SINGLE_COUNT {
        let high = SINGLE_EDGES[(single + SINGLE_HIGH_STRIDE) % SINGLE_COUNT];
        lanes[DOUBLE_COUNT + single] = (high << SINGLE_SHIFT) | SINGLE_EDGES[single];
        single += 1;
    }
    let mut half = 0;
    while half < HALF_COUNT {
        let mut quad = HALF_EDGES[half];
        let mut position = 0;
        while position < HALF_LANES.len() {
            let (stride, shift) = HALF_LANES[position];
            quad |= HALF_EDGES[(half + stride) % HALF_COUNT] << shift;
            position += 1;
        }
        lanes[DOUBLE_COUNT + SINGLE_COUNT + half] = quad;
        half += 1;
    }
    lanes
}

const LANE_PATTERNS: [u64; LANE_COUNT] = lane_patterns();

pub const PROFILE: Profile = Profile {
    vectors: true,
    window: Window { writable_pages: 1, readonly_pages: 1 },
    value_edges: &VALUE_EDGES,
    lane_patterns: &LANE_PATTERNS,
    monitor: false,
};
