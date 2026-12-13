use kwemu_state::field::{RM as RM_FIELD, RN as RN_FIELD, RT2 as RT2_FIELD};

use crate::cases::{Choice, IMMEDIATE_12, Pattern, Profile, Window, register_choice};

const LITERAL_MASK: u32 = 0x3b00_0000;
const LITERAL_VALUE: u32 = 0x1800_0000;
const PAIR_MASK: u32 = 0x3a00_0000;
const PAIR_VALUE: u32 = 0x2800_0000;
const UNSIGNED_MASK: u32 = 0x3b00_0000;
const UNSIGNED_VALUE: u32 = 0x3900_0000;
const INDEXED_MASK: u32 = 0x3b20_0c00;
const UNSCALED_VALUE: u32 = 0x3800_0000;
const POST_VALUE: u32 = 0x3800_0400;
const UNPRIVILEGED_VALUE: u32 = 0x3800_0800;
const PRE_VALUE: u32 = 0x3800_0c00;
const REGISTER_VALUE: u32 = 0x3820_0800;
const SINGLE_MASK: u32 = 0x3a00_0000;
const SINGLE_VALUE: u32 = 0x3800_0000;
const ATOMIC_MASK: u32 = 0x3b20_0c00;
const ATOMIC_VALUE: u32 = 0x3820_0000;
const EXCLUSIVE_MASK: u32 = 0x3f00_0000;
const EXCLUSIVE_VALUE: u32 = 0x0800_0000;
const COMPARE_SWAP_MASK: u32 = 0x3f20_7c00;
const COMPARE_SWAP_VALUE: u32 = 0x0820_7c00;

const IMMEDIATE_19_LOW: u32 = 5;
const IMMEDIATE_19_WIDTH: u32 = 19;
const IMMEDIATE_9_LOW: u32 = 12;
const IMMEDIATE_9_WIDTH: u32 = 9;
const IMMEDIATE_12_LOW: u32 = 10;
const IMMEDIATE_12_WIDTH: u32 = 12;
const IMMEDIATE_7_LOW: u32 = 15;
const IMMEDIATE_7_WIDTH: u32 = 7;
const RESERVED_STATES: u32 = 16;
const WIDE_STATES: u32 = 32;
const MONITOR_STATES: u32 = 64;

const LITERAL_IMMEDIATES: [u32; 10] =
    [0, 1, 0x3_f000, 0x3_f3ff, 0x3_f400, 0x3_f7fe, 0x3_f800, 0x3_fbff, 0x4_0000, 0x7_ffff];
const UNSCALED_IMMEDIATES: [u32; 6] = [0, 1, 0xff, 0x100, 0x1f8, 0x1ff];
const PAIR_IMMEDIATES: [u32; 4] = [0, 1, 0x40, 0x7f];
const RESERVED_IMMEDIATES: [u32; 7] = [0, 0x1ff, 0xaa, 0x155, 0x40, 0x80, 0x1c0];
const BASES: [u32; 3] = [0, 30, 31];
const RESERVED_BASES: [u32; 2] = [0, 31];
const TRANSFERS: [u32; 4] = [0, 1, 30, 31];
const SECOND_TRANSFERS: [u32; 3] = [0, 2, 30];
const EXCLUSIVE_SECOND_TRANSFERS: [u32; 4] = [0, 1, 30, 31];
const INDEX_REGISTERS: [u32; 3] = [1, 2, 31];
const ATOMIC_SOURCES: [u32; 4] = [0, 1, 2, 31];
const COMPARE_TRANSFERS: [u32; 5] = [0, 1, 2, 30, 31];
const RESERVED_TRANSFERS: [u32; 2] = [0, 31];

const VALUE_EDGES: [u64; 16] = [
    0,
    1,
    2,
    8,
    0x10,
    0x7f,
    0x80,
    0xfff,
    0x7fff_ffff,
    0x8000_0000,
    0xffff_ffff,
    0x7fff_ffff_ffff_ffff,
    0x8000_0000_0000_0000,
    u64::MAX,
    0xffff_ffff_ffff_fff8,
    0x1_0000_0000,
];

const WRITABLE_PAGES: u32 = 2;
const READONLY_PAGES: u32 = 1;

const BASE: Choice = register_choice(RN_FIELD.low(), &BASES);
const RESERVED_BASE: Choice = register_choice(RN_FIELD.low(), &RESERVED_BASES);
const TRANSFER: Choice = register_choice(0, &TRANSFERS);
const RESERVED_TRANSFER: Choice = register_choice(0, &RESERVED_TRANSFERS);
const COMPARE_TRANSFER: Choice = register_choice(0, &COMPARE_TRANSFERS);
const SECOND_TRANSFER: Choice = register_choice(RT2_FIELD.low(), &SECOND_TRANSFERS);
const EXCLUSIVE_SECOND: Choice = register_choice(RT2_FIELD.low(), &EXCLUSIVE_SECOND_TRANSFERS);
const INDEX_REGISTER: Choice = register_choice(RM_FIELD.low(), &INDEX_REGISTERS);
const ATOMIC_SOURCE: Choice = register_choice(RM_FIELD.low(), &ATOMIC_SOURCES);

const LITERAL_CHOICES: [Choice; 2] =
    [Choice::new(IMMEDIATE_19_LOW, IMMEDIATE_19_WIDTH, &LITERAL_IMMEDIATES), TRANSFER];
const PAIR_CHOICES: [Choice; 4] =
    [Choice::new(IMMEDIATE_7_LOW, IMMEDIATE_7_WIDTH, &PAIR_IMMEDIATES), BASE, SECOND_TRANSFER, TRANSFER];
const UNSIGNED_CHOICES: [Choice; 3] =
    [Choice::new(IMMEDIATE_12_LOW, IMMEDIATE_12_WIDTH, &IMMEDIATE_12), BASE, TRANSFER];
const INDEXED_CHOICES: [Choice; 3] =
    [Choice::new(IMMEDIATE_9_LOW, IMMEDIATE_9_WIDTH, &UNSCALED_IMMEDIATES), BASE, TRANSFER];
const REGISTER_CHOICES: [Choice; 3] = [INDEX_REGISTER, BASE, TRANSFER];
const SINGLE_CHOICES: [Choice; 3] =
    [Choice::new(IMMEDIATE_9_LOW, IMMEDIATE_9_WIDTH, &RESERVED_IMMEDIATES), RESERVED_BASE, RESERVED_TRANSFER];
const ATOMIC_CHOICES: [Choice; 3] = [ATOMIC_SOURCE, BASE, TRANSFER];
const EXCLUSIVE_CHOICES: [Choice; 4] = [ATOMIC_SOURCE, EXCLUSIVE_SECOND, BASE, TRANSFER];
const COMPARE_SWAP_CHOICES: [Choice; 3] = [ATOMIC_SOURCE, BASE, COMPARE_TRANSFER];

pub const PATTERNS: &[Pattern] = &[
    Pattern::new("literal", LITERAL_MASK, LITERAL_VALUE, &LITERAL_CHOICES),
    Pattern::new("pair", PAIR_MASK, PAIR_VALUE, &PAIR_CHOICES).with_states(WIDE_STATES),
    Pattern::new("single unsigned offset", UNSIGNED_MASK, UNSIGNED_VALUE, &UNSIGNED_CHOICES),
    Pattern::new("single unscaled", INDEXED_MASK, UNSCALED_VALUE, &INDEXED_CHOICES),
    Pattern::new("single post index", INDEXED_MASK, POST_VALUE, &INDEXED_CHOICES),
    Pattern::new("single unprivileged", INDEXED_MASK, UNPRIVILEGED_VALUE, &INDEXED_CHOICES),
    Pattern::new("single pre index", INDEXED_MASK, PRE_VALUE, &INDEXED_CHOICES),
    Pattern::new("single register offset", INDEXED_MASK, REGISTER_VALUE, &REGISTER_CHOICES)
        .with_states(WIDE_STATES),
    Pattern::new("single reserved", SINGLE_MASK, SINGLE_VALUE, &SINGLE_CHOICES).with_states(RESERVED_STATES),
    Pattern::new("atomic memory operation", ATOMIC_MASK, ATOMIC_VALUE, &ATOMIC_CHOICES)
        .with_states(WIDE_STATES),
    Pattern::new("exclusive and ordered", EXCLUSIVE_MASK, EXCLUSIVE_VALUE, &EXCLUSIVE_CHOICES)
        .with_states(MONITOR_STATES),
    Pattern::new("compare and swap", COMPARE_SWAP_MASK, COMPARE_SWAP_VALUE, &COMPARE_SWAP_CHOICES)
        .with_states(MONITOR_STATES),
];

pub const PROFILE: Profile = Profile {
    vectors: true,
    window: Window { writable_pages: WRITABLE_PAGES, readonly_pages: READONLY_PAGES },
    value_edges: &VALUE_EDGES,
    lane_patterns: &[],
    monitor: true,
};
