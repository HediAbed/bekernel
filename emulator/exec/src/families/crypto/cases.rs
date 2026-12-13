use kwemu_state::field::{RA as RA_FIELD, RM as RM_FIELD, RN as RN_FIELD, REGISTER_WIDTH};

use super::{
    AES_MASK, AES_VALUE, FOUR_REGISTER_MASK, FOUR_REGISTER_VALUE, SHA512_THREE_REGISTER_VALUE,
    SHA512_TWO_REGISTER_VALUE, SHA_THREE_REGISTER_MASK, SHA_THREE_REGISTER_VALUE, SHA_TWO_REGISTER_MASK,
    SHA_TWO_REGISTER_VALUE, XAR_MASK, XAR_VALUE,
};
use crate::cases::{
    Choice, INTEGER_EDGES, Pattern, Profile, Window, register_choice,
};

const SHA512_THREE_REGISTER_CLASS_MASK: u32 = 0xffe0_8000;
const SHA512_TWO_REGISTER_CLASS_MASK: u32 = 0xffff_8000;
const CRYPTO_OP0_MASK: u32 = 0xff00_0000;
const CRYPTO_OP0_VALUE: u32 = 0xce00_0000;
const CRYPTO_TOP_MASK: u32 = 0xfe00_0000;
const CRYPTO_TOP_VALUE: u32 = 0xce00_0000;
const OP2_LOW: u32 = 21;
const OP2_WIDTH: u32 = 3;
const OP2_VALUES: [u32; 8] = [0, 1, 2, 3, 4, 5, 6, 7];
const REGISTERS: [u32; 4] = [0, 1, 2, 31];
const RESERVED_DESTINATION: [u32; 2] = [0, 31];
const RESERVED_FIRST: [u32; 2] = [1, 31];
const RESERVED_SECOND: [u32; 2] = [2, 31];

const RD: Choice = register_choice(0, &REGISTERS);
const RN: Choice = register_choice(RN_FIELD.low(), &REGISTERS);
const RM: Choice = register_choice(RM_FIELD.low(), &REGISTERS);
const RA: Choice = Choice::new(RA_FIELD.low(), REGISTER_WIDTH, &REGISTERS);
const RESERVED_RD: Choice = register_choice(0, &RESERVED_DESTINATION);
const RESERVED_RN: Choice = register_choice(RN_FIELD.low(), &RESERVED_FIRST);
const RESERVED_RM: Choice = register_choice(RM_FIELD.low(), &RESERVED_SECOND);
const OP2: Choice = Choice::new(OP2_LOW, OP2_WIDTH, &OP2_VALUES);

const TWO_REGISTERS: [Choice; 2] = [RN, RD];
const THREE_REGISTERS: [Choice; 3] = [RM, RN, RD];
const FOUR_REGISTERS: [Choice; 4] = [RM, RA, RN, RD];
const RESERVED_REGISTERS: [Choice; 3] = [RESERVED_RM, RESERVED_RN, RESERVED_RD];
const OUTSIDE_CHOICES: [Choice; 4] = [OP2, RESERVED_RM, RESERVED_RN, RESERVED_RD];

pub const PATTERNS: &[Pattern] = &[
    Pattern::new("aes", AES_MASK, AES_VALUE, &TWO_REGISTERS),
    Pattern::new("sha three register", SHA_THREE_REGISTER_MASK, SHA_THREE_REGISTER_VALUE, &THREE_REGISTERS),
    Pattern::new("sha two register", SHA_TWO_REGISTER_MASK, SHA_TWO_REGISTER_VALUE, &TWO_REGISTERS),
    Pattern::new(
        "sha512 three register",
        SHA512_THREE_REGISTER_CLASS_MASK,
        SHA512_THREE_REGISTER_VALUE,
        &THREE_REGISTERS,
    ),
    Pattern::new(
        "sha512 two register",
        SHA512_TWO_REGISTER_CLASS_MASK,
        SHA512_TWO_REGISTER_VALUE,
        &TWO_REGISTERS,
    ),
    Pattern::new("four register", FOUR_REGISTER_MASK, FOUR_REGISTER_VALUE, &FOUR_REGISTERS),
    Pattern::new("xar", XAR_MASK, XAR_VALUE, &THREE_REGISTERS),
    Pattern::new("sha3 space", CRYPTO_OP0_MASK, CRYPTO_OP0_VALUE, &RESERVED_REGISTERS),
    Pattern::new("crypto op0 any", CRYPTO_TOP_MASK, CRYPTO_TOP_VALUE, &OUTSIDE_CHOICES),
];

const LANE_PATTERNS: [u64; 14] = [
    0,
    u64::MAX,
    1,
    0x8000_0000_0000_0000,
    0x0101_0101_0101_0101,
    0x8080_8080_8080_8080,
    0x7f7f_7f7f_7f7f_7f7f,
    0x6363_6363_6363_6363,
    0x1b1b_1b1b_1b1b_1b1b,
    0x00ff_00ff_00ff_00ff,
    0x5555_5555_5555_5555,
    0xaaaa_aaaa_aaaa_aaaa,
    0x0000_0001_0000_0001,
    0xffff_ffff_0000_0000,
];

const WINDOW: Window = Window { writable_pages: 1, readonly_pages: 1 };

pub const PROFILE: Profile =
    Profile { vectors: true, window: WINDOW, value_edges: &INTEGER_EDGES, lane_patterns: &LANE_PATTERNS, monitor: false };
