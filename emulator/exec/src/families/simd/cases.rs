use kwemu_state::field::{RD, RM as RM_FIELD, RN as RN_FIELD};

use crate::cases::{Choice, INTEGER_EDGES, Pattern, Profile, REDUCED_STATES, Window, register_choice};

const VECTOR_THREE_SAME: u32 = 0x0e20_0400;
const VECTOR_THREE_SAME_MASK: u32 = 0x9f20_0400;
const SCALAR_THREE_SAME: u32 = 0x5e20_0400;
const SCALAR_THREE_SAME_MASK: u32 = 0xdf20_0400;
const VECTOR_ACROSS: u32 = 0x0e30_0800;
const VECTOR_MISC: u32 = 0x0e20_0800;
const VECTOR_MISC_MASK: u32 = 0x9f3e_0c00;
const SCALAR_PAIRWISE: u32 = 0x5e30_0800;
const SCALAR_MISC: u32 = 0x5e20_0800;
const SCALAR_MISC_MASK: u32 = 0xdf3e_0c00;
const VECTOR_DIFFERENT: u32 = 0x0e20_0000;
const VECTOR_DIFFERENT_MASK: u32 = 0x9f20_0c00;
const SCALAR_DIFFERENT: u32 = 0x5e20_0000;
const SCALAR_DIFFERENT_MASK: u32 = 0xdf20_0c00;
const VECTOR_SHIFT: u32 = 0x0f00_0400;
const VECTOR_SHIFT_MASK: u32 = 0x9f80_0400;
const SCALAR_SHIFT: u32 = 0x5f00_0400;
const SCALAR_SHIFT_MASK: u32 = 0xdf80_0400;
const VECTOR_INDEXED: u32 = 0x0f00_0000;
const VECTOR_INDEXED_MASK: u32 = 0x9f00_0400;
const SCALAR_INDEXED: u32 = 0x5f00_0000;
const SCALAR_INDEXED_MASK: u32 = 0xdf00_0400;
const VECTOR_RESERVED_MASK: u32 = 0x9f20_0400;
const VECTOR_RESERVED: u32 = 0x0e00_0400;
const SCALAR_RESERVED_MASK: u32 = 0xdf20_0400;
const SCALAR_RESERVED: u32 = 0x5e00_0400;
const VECTOR_MISC_RESERVED_MASK: u32 = 0x9f20_0c00;
const VECTOR_MISC_RESERVED: u32 = 0x0e20_0800;
const SCALAR_MISC_RESERVED_MASK: u32 = 0xdf20_0c00;
const SCALAR_MISC_RESERVED: u32 = 0x5e20_0800;
const SCALAR_COPY_MASK: u32 = 0xdfe0_8400;
const SCALAR_COPY: u32 = 0x5e00_0400;
const VECTOR_COPY_MASK: u32 = 0x9fe0_8400;
const VECTOR_COPY: u32 = 0x0e00_0400;
const TABLE_MASK: u32 = 0xbf20_8c00;
const TABLE: u32 = 0x0e00_0000;
const PERMUTE: u32 = 0x0e00_0800;
const EXTRACT_MASK: u32 = 0xbf20_8400;
const EXTRACT: u32 = 0x2e00_0000;
const MODIFIED_MASK: u32 = 0x9ff8_0400;
const MODIFIED: u32 = 0x0f00_0400;
const LOGICAL_MASK: u32 = 0x9f20_fc00;
const LOGICAL: u32 = 0x0e20_1c00;
const STRUCTURE_MASK: u32 = 0xbf00_0000;
const MULTIPLE: u32 = 0x0c00_0000;
const SINGLE: u32 = 0x0d00_0000;

const MISC_UPPER_LOW: u32 = 17;
const MISC_UPPER_WIDTH: u32 = 4;
const ELEMENT_REGISTER_LOW: u32 = 16;
const ELEMENT_REGISTER_WIDTH: u32 = 5;
const FLOAT_STATES: u32 = REDUCED_STATES;
const WRITABLE_PAGES: u32 = 2;
const READONLY_PAGES: u32 = 1;

const REGISTERS: [u32; 4] = [0, 1, 2, 31];
const TABLE_BASES: [u32; 4] = [0, 1, 30, 31];
const MEMORY_BASES: [u32; 3] = [0, 30, 31];
const MEMORY_TRANSFERS: [u32; 4] = [0, 1, 30, 31];
const MEMORY_OFFSETS: [u32; 4] = [0, 1, 2, 31];
const MISC_UPPER_VALUES: [u32; 6] = [0, 0xf, 1, 2, 8, 3];
const ELEMENT_REGISTERS: [u32; 6] = [0, 1, 0x10, 0x11, 0x1f, 0x0f];

const RD_CHOICE: Choice = register_choice(RD.low(), &REGISTERS);
const RN_CHOICE: Choice = register_choice(RN_FIELD.low(), &REGISTERS);
const RM_CHOICE: Choice = register_choice(RM_FIELD.low(), &REGISTERS);
const TABLE_RN: Choice = register_choice(RN_FIELD.low(), &TABLE_BASES);
const MEMORY_RN: Choice = register_choice(RN_FIELD.low(), &MEMORY_BASES);
const MEMORY_RT: Choice = register_choice(RD.low(), &MEMORY_TRANSFERS);
const MEMORY_RM: Choice = register_choice(RM_FIELD.low(), &MEMORY_OFFSETS);
const MISC_UPPER: Choice = Choice::new(MISC_UPPER_LOW, MISC_UPPER_WIDTH, &MISC_UPPER_VALUES);
const ELEMENT_RM: Choice = Choice::new(ELEMENT_REGISTER_LOW, ELEMENT_REGISTER_WIDTH, &ELEMENT_REGISTERS);

const TWO_REGISTERS: [Choice; 2] = [RN_CHOICE, RD_CHOICE];
const THREE_REGISTERS: [Choice; 3] = [RM_CHOICE, RN_CHOICE, RD_CHOICE];
const TABLE_REGISTERS: [Choice; 3] = [RM_CHOICE, TABLE_RN, RD_CHOICE];
const ELEMENT_REGISTERS_CHOICES: [Choice; 3] = [ELEMENT_RM, RN_CHOICE, RD_CHOICE];
const MISC_RESERVED_CHOICES: [Choice; 3] = [MISC_UPPER, RN_CHOICE, RD_CHOICE];
const MEMORY_CHOICES: [Choice; 3] = [MEMORY_RM, MEMORY_RN, MEMORY_RT];

pub const PATTERNS: &[Pattern] = &[
    Pattern::new("three same", VECTOR_THREE_SAME_MASK, VECTOR_THREE_SAME, &THREE_REGISTERS),
    Pattern::new("scalar three same", SCALAR_THREE_SAME_MASK, SCALAR_THREE_SAME, &THREE_REGISTERS),
    Pattern::new("across lanes", VECTOR_MISC_MASK, VECTOR_ACROSS, &TWO_REGISTERS),
    Pattern::new("two register misc", VECTOR_MISC_MASK, VECTOR_MISC, &TWO_REGISTERS),
    Pattern::new("scalar pairwise", SCALAR_MISC_MASK, SCALAR_PAIRWISE, &TWO_REGISTERS),
    Pattern::new("scalar two register misc", SCALAR_MISC_MASK, SCALAR_MISC, &TWO_REGISTERS),
    Pattern::new("three different", VECTOR_DIFFERENT_MASK, VECTOR_DIFFERENT, &THREE_REGISTERS),
    Pattern::new("scalar three different", SCALAR_DIFFERENT_MASK, SCALAR_DIFFERENT, &THREE_REGISTERS),
    Pattern::new("shift by immediate", VECTOR_SHIFT_MASK, VECTOR_SHIFT, &TWO_REGISTERS)
        .with_states(FLOAT_STATES),
    Pattern::new("scalar shift by immediate", SCALAR_SHIFT_MASK, SCALAR_SHIFT, &TWO_REGISTERS)
        .with_states(FLOAT_STATES),
    Pattern::new("by element", VECTOR_INDEXED_MASK, VECTOR_INDEXED, &ELEMENT_REGISTERS_CHOICES)
        .with_states(FLOAT_STATES),
    Pattern::new("scalar by element", SCALAR_INDEXED_MASK, SCALAR_INDEXED, &ELEMENT_REGISTERS_CHOICES)
        .with_states(FLOAT_STATES),
    Pattern::new("three same reserved", VECTOR_RESERVED_MASK, VECTOR_RESERVED, &THREE_REGISTERS)
        .with_states(FLOAT_STATES),
    Pattern::new("scalar three same reserved", SCALAR_RESERVED_MASK, SCALAR_RESERVED, &THREE_REGISTERS)
        .with_states(FLOAT_STATES),
    Pattern::new("two register misc reserved", VECTOR_MISC_RESERVED_MASK, VECTOR_MISC_RESERVED, &MISC_RESERVED_CHOICES)
        .with_states(FLOAT_STATES),
    Pattern::new(
        "scalar two register misc reserved",
        SCALAR_MISC_RESERVED_MASK,
        SCALAR_MISC_RESERVED,
        &MISC_RESERVED_CHOICES,
    )
    .with_states(FLOAT_STATES),
    Pattern::new("scalar copy", SCALAR_COPY_MASK, SCALAR_COPY, &TWO_REGISTERS),
    Pattern::new("copy", VECTOR_COPY_MASK, VECTOR_COPY, &TWO_REGISTERS),
    Pattern::new("table lookup", TABLE_MASK, TABLE, &TABLE_REGISTERS),
    Pattern::new("permute", TABLE_MASK, PERMUTE, &THREE_REGISTERS),
    Pattern::new("extract", EXTRACT_MASK, EXTRACT, &THREE_REGISTERS),
    Pattern::new("modified immediate", MODIFIED_MASK, MODIFIED, &[RD_CHOICE]).with_states(FLOAT_STATES),
    Pattern::new("logical", LOGICAL_MASK, LOGICAL, &THREE_REGISTERS),
    Pattern::new("multiple structures", STRUCTURE_MASK, MULTIPLE, &MEMORY_CHOICES),
    Pattern::new("single structure", STRUCTURE_MASK, SINGLE, &MEMORY_CHOICES),
];

const DOUBLE_EXPONENTS: &[u64] = &[0, 1, 0x3fe, 0x3ff, 0x400, 0x7fe, 0x7ff, 0x433, 0x43e, 0x43f, 0x41e, 0x41f];
const DOUBLE_FRACTIONS: &[u64] = &[
    0,
    1,
    0x8_0000_0000_0000,
    0x4_0000_0000_0000,
    0xf_ffff_ffff_ffff,
    0x5_5555_5555_5555,
    0x0_0000_0010_0000,
];
const SINGLE_EXPONENTS: &[u64] = &[0, 1, 0x7e, 0x7f, 0x80, 0xfe, 0xff, 0x96, 0x9d, 0x9e, 0x9f];
const SINGLE_FRACTIONS: &[u64] = &[0, 1, 0x40_0000, 0x20_0000, 0x7f_ffff, 0x55_5555, 0x7f_ffe0];
const HALF_EXPONENTS: &[u64] = &[0, 1, 0xe, 0xf, 0x1e, 0x1f];
const HALF_FRACTIONS: &[u64] = &[0, 1, 0x200, 0x100, 0x3ff, 0x155];
const DOUBLE_COUNT: usize = 2 * DOUBLE_EXPONENTS.len() * DOUBLE_FRACTIONS.len();
const SINGLE_COUNT: usize = 2 * SINGLE_EXPONENTS.len() * SINGLE_FRACTIONS.len();
const HALF_COUNT: usize = 2 * HALF_EXPONENTS.len() * HALF_FRACTIONS.len();
const DOUBLE_FRACTION_BITS: u32 = 52;
const SINGLE_FRACTION_BITS: u32 = 23;
const HALF_FRACTION_BITS: u32 = 10;
const DOUBLE_SIGN_SHIFT: u32 = 63;
const SINGLE_SIGN_SHIFT: u32 = 31;
const HALF_SIGN_SHIFT: u32 = 15;
const SINGLE_HIGH_SHIFT: u32 = 32;
const SINGLE_HIGH_STRIDE: usize = 7;
const HALF_STRIDES: [(usize, u32); 3] = [(1, 16), (5, 32), (11, 48)];

const INTEGER_LANES: [u64; 24] = [
    0,
    u64::MAX,
    1,
    0x8000_0000_0000_0000,
    0x0101_0101_0101_0101,
    0x8080_8080_8080_8080,
    0x7f7f_7f7f_7f7f_7f7f,
    0x7fff_7fff_7fff_7fff,
    0x8000_8000_8000_8000,
    0x7fff_ffff_7fff_ffff,
    0x8000_0000_8000_0000,
    0x0000_0001_0000_0001,
    0xffff_ffff_0000_0000,
    0x00ff_00ff_00ff_00ff,
    0x5555_5555_5555_5555,
    0xaaaa_aaaa_aaaa_aaaa,
    0x0123_4567_89ab_cdef,
    0xfedc_ba98_7654_3210,
    0x0807_0605_0403_0201,
    0xf8f9_fafb_fcfd_feff,
    0x4020_1008_0402_0180,
    0x3f40_ffc0_e0f0_f8fc,
    0x0020_0040_0080_0100,
    0xffe0_ffc0_ff80_ff00,
];

const fn float_pattern(
    index: usize,
    (exponents, fractions): (&[u64], &[u64]),
    (fraction_bits, sign_shift): (u32, u32),
) -> u64 {
    let per_sign = exponents.len() * fractions.len();
    let sign = (index / per_sign) as u64;
    let rest = index % per_sign;
    let exponent = exponents[rest / fractions.len()];
    let fraction = fractions[rest % fractions.len()];
    sign.wrapping_shl(sign_shift) | exponent.wrapping_shl(fraction_bits) | fraction
}

const fn double_patterns() -> [u64; DOUBLE_COUNT] {
    let mut patterns = [0_u64; DOUBLE_COUNT];
    let mut index = 0;
    while index < DOUBLE_COUNT {
        patterns[index] = float_pattern(
            index,
            (DOUBLE_EXPONENTS, DOUBLE_FRACTIONS),
            (DOUBLE_FRACTION_BITS, DOUBLE_SIGN_SHIFT),
        );
        index += 1;
    }
    patterns
}

const fn single_patterns() -> [u64; SINGLE_COUNT] {
    let mut patterns = [0_u64; SINGLE_COUNT];
    let mut index = 0;
    while index < SINGLE_COUNT {
        let spec = (SINGLE_EXPONENTS, SINGLE_FRACTIONS);
        let bits = (SINGLE_FRACTION_BITS, SINGLE_SIGN_SHIFT);
        let low = float_pattern(index, spec, bits);
        let high = float_pattern((index + SINGLE_HIGH_STRIDE) % SINGLE_COUNT, spec, bits);
        patterns[index] = high.wrapping_shl(SINGLE_HIGH_SHIFT) | low;
        index += 1;
    }
    patterns
}

const fn half_patterns() -> [u64; HALF_COUNT] {
    let mut patterns = [0_u64; HALF_COUNT];
    let mut index = 0;
    while index < HALF_COUNT {
        let spec = (HALF_EXPONENTS, HALF_FRACTIONS);
        let bits = (HALF_FRACTION_BITS, HALF_SIGN_SHIFT);
        let mut quad = float_pattern(index, spec, bits);
        let mut position = 0;
        while position < HALF_STRIDES.len() {
            let (stride, shift) = HALF_STRIDES[position];
            quad |= float_pattern((index + stride) % HALF_COUNT, spec, bits).wrapping_shl(shift);
            position += 1;
        }
        patterns[index] = quad;
        index += 1;
    }
    patterns
}

const LANE_COUNT: usize = INTEGER_LANES.len() + DOUBLE_COUNT + SINGLE_COUNT + HALF_COUNT;

const fn lane_patterns() -> [u64; LANE_COUNT] {
    let mut lanes = [0_u64; LANE_COUNT];
    let (doubles, singles, halves) = (double_patterns(), single_patterns(), half_patterns());
    let mut next = 0;
    let mut index = 0;
    while index < INTEGER_LANES.len() {
        lanes[next] = INTEGER_LANES[index];
        next += 1;
        index += 1;
    }
    index = 0;
    while index < DOUBLE_COUNT {
        lanes[next] = doubles[index];
        next += 1;
        index += 1;
    }
    index = 0;
    while index < SINGLE_COUNT {
        lanes[next] = singles[index];
        next += 1;
        index += 1;
    }
    index = 0;
    while index < HALF_COUNT {
        lanes[next] = halves[index];
        next += 1;
        index += 1;
    }
    lanes
}

const LANE_PATTERNS: [u64; LANE_COUNT] = lane_patterns();

const EXTRA_VALUE_EDGES: [u64; 12] = [
    8,
    0x10,
    0x20,
    0x40,
    0xfff,
    0x1000,
    0xffff_ffff_ffff_fff8,
    0xffff_ffff_ffff_ffc0,
    0xffff_ffff_ffff_ff00,
    0x1_0000_0000,
    0x0102_0304_0506_0708,
    0xf0e0_d0c0_b0a0_9080,
];
const INTEGER_EDGE_COUNT: usize = INTEGER_EDGES.len();
const VALUE_EDGE_COUNT: usize = INTEGER_EDGE_COUNT + EXTRA_VALUE_EDGES.len();

const fn value_edges() -> [u64; VALUE_EDGE_COUNT] {
    let mut edges = [0_u64; VALUE_EDGE_COUNT];
    let mut index = 0;
    while index < INTEGER_EDGE_COUNT {
        edges[index] = INTEGER_EDGES[index];
        index += 1;
    }
    let mut extra = 0;
    while extra < EXTRA_VALUE_EDGES.len() {
        edges[INTEGER_EDGE_COUNT + extra] = EXTRA_VALUE_EDGES[extra];
        extra += 1;
    }
    edges
}

const VALUE_EDGES: [u64; VALUE_EDGE_COUNT] = value_edges();

pub const PROFILE: Profile = Profile {
    vectors: true,
    window: Window { writable_pages: WRITABLE_PAGES, readonly_pages: READONLY_PAGES },
    value_edges: &VALUE_EDGES,
    lane_patterns: &LANE_PATTERNS,
    monitor: false,
};
