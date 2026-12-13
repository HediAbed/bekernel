use crate::simd::{
    F32X4_ABS, F32X4_ADD, F32X4_CONVERT_I32X4_S, F32X4_CONVERT_I32X4_U, F32X4_DIV, F32X4_EQ, F32X4_GE,
    F32X4_GT, F32X4_LE, F32X4_LT, F32X4_MAX, F32X4_MIN, F32X4_MUL, F32X4_NEG, F32X4_SQRT, F32X4_SUB,
    F64X2_ABS, F64X2_ADD, F64X2_DIV, F64X2_EQ, F64X2_GE, F64X2_GT, F64X2_LE, F64X2_LT, F64X2_MAX, F64X2_MIN,
    F64X2_MUL, F64X2_NEG, F64X2_SQRT, F64X2_SUB, I8X16_ADD, I8X16_EQ, I8X16_EXTRACT_LANE_S, I8X16_GE_S,
    I8X16_GE_U, I8X16_GT_S, I8X16_GT_U, I8X16_LE_S, I8X16_LT_S, I8X16_NE, I8X16_POPCNT, I8X16_REPLACE_LANE,
    I8X16_SHL, I8X16_SHR_S, I8X16_SHR_U, I8X16_SUB, I16X8_EQ, I16X8_EXTRACT_LANE_S, I16X8_REPLACE_LANE,
    I16X8_SHL, I32X4_ADD, I32X4_EQ, I32X4_EXTRACT_LANE, I32X4_REPLACE_LANE, I32X4_SHL, I32X4_SHR_S,
    I32X4_SHR_U, I32X4_SUB, I32X4_TRUNC_SAT_F32X4_S, I32X4_TRUNC_SAT_F32X4_U, I64X2_ADD, I64X2_EQ,
    I64X2_GT_S, I64X2_LT_S, I64X2_NE, I64X2_SHL, I64X2_SHR_U,
};

pub const NONE: u32 = 0xffff;
pub const NOT: u32 = 0;
pub const LANE_SIZES: usize = 4;
pub const WIDENING_SIZES: usize = 3;
pub const WIDENING_SELECTORS: usize = 4;

const I16X8_ADD: u32 = 0x8e;
const I64X2_SUB: u32 = 0xd1;
const I16X8_SUB: u32 = 0x91;
const I16X8_MUL: u32 = 0x95;
const I32X4_MUL: u32 = 0xb5;
const I32X4_NE: u32 = 0x38;
const I16X8_NE: u32 = 0x2e;
const I16X8_LT_S: u32 = 0x2f;
const I32X4_LT_S: u32 = 0x39;
const I16X8_GT_S: u32 = 0x31;
const I32X4_GT_S: u32 = 0x3b;
const I16X8_LE_S: u32 = 0x33;
const I32X4_LE_S: u32 = 0x3d;
const I64X2_LE_S: u32 = 0xda;
const I16X8_GE_S: u32 = 0x35;
const I32X4_GE_S: u32 = 0x3f;
const I64X2_GE_S: u32 = 0xdb;
const I16X8_GT_U: u32 = 0x32;
const I32X4_GT_U: u32 = 0x3c;
const I16X8_GE_U: u32 = 0x36;
const I32X4_GE_U: u32 = 0x40;
const I8X16_MIN_S: u32 = 0x76;
const I16X8_MIN_S: u32 = 0x96;
const I32X4_MIN_S: u32 = 0xb6;
const I8X16_MIN_U: u32 = 0x77;
const I16X8_MIN_U: u32 = 0x97;
const I32X4_MIN_U: u32 = 0xb7;
const I8X16_MAX_S: u32 = 0x78;
const I16X8_MAX_S: u32 = 0x98;
const I32X4_MAX_S: u32 = 0xb8;
const I8X16_MAX_U: u32 = 0x79;
const I16X8_MAX_U: u32 = 0x99;
const I32X4_MAX_U: u32 = 0xb9;
const I8X16_AVGR_U: u32 = 0x7b;
const I16X8_AVGR_U: u32 = 0x9b;
const I16X8_SHR_S: u32 = 0x8c;
const I16X8_SHR_U: u32 = 0x8d;
const I64X2_SHR_S: u32 = 0xcc;
const I8X16_ABS: u32 = 0x60;
const I16X8_ABS: u32 = 0x80;
const I32X4_ABS: u32 = 0xa0;
const I64X2_ABS: u32 = 0xc0;
const I8X16_NEG: u32 = 0x61;
const I16X8_NEG: u32 = 0x81;
const I32X4_NEG: u32 = 0xa1;
const I64X2_NEG: u32 = 0xc1;
const I16X8_EXTEND_LOW_I8X16_S: u32 = 0x87;
const I16X8_EXTEND_HIGH_I8X16_S: u32 = 0x88;
const I16X8_EXTEND_LOW_I8X16_U: u32 = 0x89;
const I16X8_EXTEND_HIGH_I8X16_U: u32 = 0x8a;
const I32X4_EXTEND_LOW_I16X8_S: u32 = 0xa7;
const I32X4_EXTEND_HIGH_I16X8_S: u32 = 0xa8;
const I32X4_EXTEND_LOW_I16X8_U: u32 = 0xa9;
const I32X4_EXTEND_HIGH_I16X8_U: u32 = 0xaa;
const I64X2_EXTEND_LOW_I32X4_S: u32 = 0xc7;
const I64X2_EXTEND_HIGH_I32X4_S: u32 = 0xc8;
const I64X2_EXTEND_LOW_I32X4_U: u32 = 0xc9;
const I64X2_EXTEND_HIGH_I32X4_U: u32 = 0xca;
const I16X8_EXTMUL_LOW_I8X16_S: u32 = 0x9c;
const I16X8_EXTMUL_HIGH_I8X16_S: u32 = 0x9d;
const I16X8_EXTMUL_LOW_I8X16_U: u32 = 0x9e;
const I16X8_EXTMUL_HIGH_I8X16_U: u32 = 0x9f;
const I32X4_EXTMUL_LOW_I16X8_S: u32 = 0xbc;
const I32X4_EXTMUL_HIGH_I16X8_S: u32 = 0xbd;
const I32X4_EXTMUL_LOW_I16X8_U: u32 = 0xbe;
const I32X4_EXTMUL_HIGH_I16X8_U: u32 = 0xbf;
const I64X2_EXTMUL_LOW_I32X4_S: u32 = 0xdc;
const I64X2_EXTMUL_HIGH_I32X4_S: u32 = 0xdd;
const I64X2_EXTMUL_LOW_I32X4_U: u32 = 0xde;
const I64X2_EXTMUL_HIGH_I32X4_U: u32 = 0xdf;

pub type ByLane = [u32; LANE_SIZES];
pub type Widening = [[u32; WIDENING_SELECTORS]; WIDENING_SIZES];

pub const ADD: ByLane = [I8X16_ADD, I16X8_ADD, I32X4_ADD, I64X2_ADD];
pub const SUB: ByLane = [I8X16_SUB, I16X8_SUB, I32X4_SUB, I64X2_SUB];
pub const MUL: ByLane = [NONE, I16X8_MUL, I32X4_MUL, NONE];
pub const EQ: ByLane = [I8X16_EQ, I16X8_EQ, I32X4_EQ, I64X2_EQ];
pub const NE: ByLane = [I8X16_NE, I16X8_NE, I32X4_NE, I64X2_NE];
pub const LT_S: ByLane = [I8X16_LT_S, I16X8_LT_S, I32X4_LT_S, I64X2_LT_S];
pub const GT_S: ByLane = [I8X16_GT_S, I16X8_GT_S, I32X4_GT_S, I64X2_GT_S];
pub const LE_S: ByLane = [I8X16_LE_S, I16X8_LE_S, I32X4_LE_S, I64X2_LE_S];
pub const GE_S: ByLane = [I8X16_GE_S, I16X8_GE_S, I32X4_GE_S, I64X2_GE_S];
pub const GT_U: ByLane = [I8X16_GT_U, I16X8_GT_U, I32X4_GT_U, NONE];
pub const GE_U: ByLane = [I8X16_GE_U, I16X8_GE_U, I32X4_GE_U, NONE];
pub const MIN_S: ByLane = [I8X16_MIN_S, I16X8_MIN_S, I32X4_MIN_S, NONE];
pub const MIN_U: ByLane = [I8X16_MIN_U, I16X8_MIN_U, I32X4_MIN_U, NONE];
pub const MAX_S: ByLane = [I8X16_MAX_S, I16X8_MAX_S, I32X4_MAX_S, NONE];
pub const MAX_U: ByLane = [I8X16_MAX_U, I16X8_MAX_U, I32X4_MAX_U, NONE];
pub const AVGR_U: ByLane = [I8X16_AVGR_U, I16X8_AVGR_U, NONE, NONE];
pub const SHL: ByLane = [I8X16_SHL, I16X8_SHL, I32X4_SHL, I64X2_SHL];
pub const SHR_S: ByLane = [I8X16_SHR_S, I16X8_SHR_S, I32X4_SHR_S, I64X2_SHR_S];
pub const SHR_U: ByLane = [I8X16_SHR_U, I16X8_SHR_U, I32X4_SHR_U, I64X2_SHR_U];
pub const ABS: ByLane = [I8X16_ABS, I16X8_ABS, I32X4_ABS, I64X2_ABS];
pub const NEG: ByLane = [I8X16_NEG, I16X8_NEG, I32X4_NEG, I64X2_NEG];

pub const EXTEND: Widening = [
    [
        I16X8_EXTEND_LOW_I8X16_S,
        I16X8_EXTEND_HIGH_I8X16_S,
        I16X8_EXTEND_LOW_I8X16_U,
        I16X8_EXTEND_HIGH_I8X16_U,
    ],
    [
        I32X4_EXTEND_LOW_I16X8_S,
        I32X4_EXTEND_HIGH_I16X8_S,
        I32X4_EXTEND_LOW_I16X8_U,
        I32X4_EXTEND_HIGH_I16X8_U,
    ],
    [
        I64X2_EXTEND_LOW_I32X4_S,
        I64X2_EXTEND_HIGH_I32X4_S,
        I64X2_EXTEND_LOW_I32X4_U,
        I64X2_EXTEND_HIGH_I32X4_U,
    ],
];
pub const EXTMUL: Widening = [
    [
        I16X8_EXTMUL_LOW_I8X16_S,
        I16X8_EXTMUL_HIGH_I8X16_S,
        I16X8_EXTMUL_LOW_I8X16_U,
        I16X8_EXTMUL_HIGH_I8X16_U,
    ],
    [
        I32X4_EXTMUL_LOW_I16X8_S,
        I32X4_EXTMUL_HIGH_I16X8_S,
        I32X4_EXTMUL_LOW_I16X8_U,
        I32X4_EXTMUL_HIGH_I16X8_U,
    ],
    [
        I64X2_EXTMUL_LOW_I32X4_S,
        I64X2_EXTMUL_HIGH_I32X4_S,
        I64X2_EXTMUL_LOW_I32X4_U,
        I64X2_EXTMUL_HIGH_I32X4_U,
    ],
];

pub const REPLACE: [u32; WIDENING_SIZES] = [I8X16_REPLACE_LANE, I16X8_REPLACE_LANE, I32X4_REPLACE_LANE];
pub const EXTRACT_S: [u32; WIDENING_SIZES] = [I8X16_EXTRACT_LANE_S, I16X8_EXTRACT_LANE_S, I32X4_EXTRACT_LANE];

pub const POPCNT: u32 = I8X16_POPCNT;

#[derive(Debug)]
pub struct Float {
    pub abs: u32,
    pub neg: u32,
    pub sqrt: u32,
    pub add: u32,
    pub sub: u32,
    pub mul: u32,
    pub div: u32,
    pub min: u32,
    pub max: u32,
    pub eq: u32,
    pub ge: u32,
    pub gt: u32,
    pub lt: u32,
    pub le: u32,
}

pub const SINGLE: Float = Float {
    abs: F32X4_ABS,
    neg: F32X4_NEG,
    sqrt: F32X4_SQRT,
    add: F32X4_ADD,
    sub: F32X4_SUB,
    mul: F32X4_MUL,
    div: F32X4_DIV,
    min: F32X4_MIN,
    max: F32X4_MAX,
    eq: F32X4_EQ,
    ge: F32X4_GE,
    gt: F32X4_GT,
    lt: F32X4_LT,
    le: F32X4_LE,
};

pub const DOUBLE: Float = Float {
    abs: F64X2_ABS,
    neg: F64X2_NEG,
    sqrt: F64X2_SQRT,
    add: F64X2_ADD,
    sub: F64X2_SUB,
    mul: F64X2_MUL,
    div: F64X2_DIV,
    min: F64X2_MIN,
    max: F64X2_MAX,
    eq: F64X2_EQ,
    ge: F64X2_GE,
    gt: F64X2_GT,
    lt: F64X2_LT,
    le: F64X2_LE,
};

pub const CONVERT_S: u32 = F32X4_CONVERT_I32X4_S;
pub const CONVERT_U: u32 = F32X4_CONVERT_I32X4_U;
pub const TRUNC_S: u32 = I32X4_TRUNC_SAT_F32X4_S;
pub const TRUNC_U: u32 = I32X4_TRUNC_SAT_F32X4_U;

#[must_use]
pub const fn float(double: bool) -> &'static Float {
    if double { &DOUBLE } else { &SINGLE }
}
