use kwemu_state::Exit;
use kwemu_state::field::{Bit, Field, low_word, ones, rd, rm, rn};
use kwemu_state::status::FPSR_QC;

use super::element::{
    Op2, count_leading_sign_bits, count_leading_zeros, exact, map2, mask_if, narrow_saturate,
    saturate, signed, truncate, truncate_wide, unsigned_reciprocal_estimate, unsigned_rsqrt_estimate,
};
use super::lanes::{
    BITS_BYTE, BITS_WORD, Narrow, Quad, SIZE_BYTE, SIZE_DOUBLE, SIZE_HALF, SIZE_WORD, ZERO,
    get, half_of, lane_count, lane_total, per_narrow, per_size, put, read, write, write_narrowed,
    write_scalar, write_vector,
};
use super::{fp, long, shift, swar};
use crate::context::Context;
use crate::memory::Memory;

const SCALAR: Bit = Bit::new(28);
pub(super) const WIDE: Bit = Bit::new(30);
pub(super) const UNSIGNED: Bit = Bit::new(29);
pub(super) const SIZE: Field = Field::new(23, 22);
const THREE_SAME_OPCODE: Field = Field::new(15, 11);
const MISC_OPCODE: Field = Field::new(16, 12);
const VECTOR_THREE_SAME: (u32, u32) = (0x9f20_0400, 0x0e20_0400);
const VECTOR_ACROSS: (u32, u32) = (0x9f3e_0c00, 0x0e30_0800);
const VECTOR_MISC: (u32, u32) = (0x9f3e_0c00, 0x0e20_0800);
const VECTOR_DIFFERENT: (u32, u32) = (0x9f20_0c00, 0x0e20_0000);
const VECTOR_SHIFT: (u32, u32) = (0x9f80_0400, 0x0f00_0400);
const VECTOR_INDEXED: (u32, u32) = (0x9f00_0400, 0x0f00_0000);
const SCALAR_THREE_SAME: (u32, u32) = (0xdf20_0400, 0x5e20_0400);
const SCALAR_PAIRWISE: (u32, u32) = (0xdf3e_0c00, 0x5e30_0800);
const SCALAR_MISC: (u32, u32) = (0xdf3e_0c00, 0x5e20_0800);
const SCALAR_DIFFERENT: (u32, u32) = (0xdf20_0c00, 0x5e20_0000);
const SCALAR_SHIFT: (u32, u32) = (0xdf80_0400, 0x5f00_0400);
const SCALAR_INDEXED: (u32, u32) = (0xdf00_0400, 0x5f00_0000);
const FP_THREE_SAME_FIRST: u32 = 0b11000;
const SIZES_ALL: u32 = 0b1111;
const SIZES_NO_DOUBLE: u32 = 0b0111;
const SIZES_HALF_WORD: u32 = 0b0110;
const SIZES_BYTE: u32 = 0b0001;
const SIZES_DOUBLE: u32 = 0b1000;
const SIZES_NONE: u32 = 0;
const SAME_HADD: u32 = 0b00000;
const SAME_QADD: u32 = 0b00001;
const SAME_RHADD: u32 = 0b00010;
const SAME_HSUB: u32 = 0b00100;
const SAME_QSUB: u32 = 0b00101;
const SAME_CMGT: u32 = 0b00110;
const SAME_CMGE: u32 = 0b00111;
const SAME_SHL: u32 = 0b01000;
const SAME_QSHL: u32 = 0b01001;
const SAME_RSHL: u32 = 0b01010;
const SAME_QRSHL: u32 = 0b01011;
const SAME_MAX: u32 = 0b01100;
const SAME_MIN: u32 = 0b01101;
const SAME_ABD: u32 = 0b01110;
const SAME_ABA: u32 = 0b01111;
const SAME_ADD: u32 = 0b10000;
const SAME_CMTST: u32 = 0b10001;
const SAME_MLA: u32 = 0b10010;
const SAME_MUL: u32 = 0b10011;
const SAME_MAXP: u32 = 0b10100;
const SAME_MINP: u32 = 0b10101;
const SAME_QDMULH: u32 = 0b10110;
const SAME_ADDP: u32 = 0b10111;
const ACROSS_ADDL: u32 = 0b00011;
const ACROSS_ADD: u32 = 0b11011;
const ACROSS_MAX: u32 = 0b01010;
const ACROSS_MIN: u32 = 0b11010;
const ACROSS_FP_MAXNM: u32 = 0b01100;
const ACROSS_FP_MAX: u32 = 0b01111;
const MISC_SUQADD: u32 = 0b00011;
const MISC_SQABS: u32 = 0b00111;
const MISC_CMGT: u32 = 0b01000;
const MISC_CMEQ: u32 = 0b01001;
const MISC_CMLT: u32 = 0b01010;
const MISC_ABS: u32 = 0b01011;
const MISC_REV64: u32 = 0b00000;
const MISC_REV16: u32 = 0b00001;
const MISC_ADDLP: u32 = 0b00010;
const MISC_ADALP: u32 = 0b00110;
const MISC_CLS: u32 = 0b00100;
const MISC_CNT: u32 = 0b00101;
const MISC_XTN: u32 = 0b10010;
const MISC_QXTN: u32 = 0b10100;
const MISC_SHLL: u32 = 0b10011;
const MISC_RECIP: u32 = 0b11100;
const MISC_FP_FIRST: u32 = 0b01100;
const MISC_FP_LAST: u32 = 0b01111;
const MISC_FP_NARROW: u32 = 0b10110;
const MISC_FP_LONG: u32 = 0b10111;
const MISC_FP_CONVERT_FIRST: u32 = 0b11000;
const MISC_FP_CONVERT_LAST: u32 = 0b11011;
const MISC_FP_ESTIMATE_FIRST: u32 = 0b11101;
const MISC_FP_ESTIMATE_LAST: u32 = 0b11111;
const MISC_FP_SCALAR_FIRST: u32 = 0b10110;
const PAIRWISE_ADDP: u32 = 0b11011;
const PAIRWISE_FP_MAXNM: u32 = 0b01100;
const PAIRWISE_FP_ADD: u32 = 0b01101;
const PAIRWISE_FP_MAX: u32 = 0b01111;
const REV_CONTAINER_HALF: u32 = 1;
const REV_CONTAINER_WORD: u32 = 2;
const REV_CONTAINER_DOUBLE: u32 = 3;
const SIZE_RECIP_FIRST_INTEGER: u32 = 2;
const PAIR: u32 = 2;
const HALF_REGISTER_BYTES: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op1 {
    Cls,
    Clz,
    Cnt,
    Not,
    Rbit,
    SqAbs,
    SqNeg,
    Abs,
    Neg,
    CmGt0,
    CmGe0,
    CmEq0,
    CmLe0,
    CmLt0,
    SuqAdd,
    UsqAdd,
    Urecpe,
    Ursqrte,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Narrowing {
    Truncate,
    SignedSaturate,
    UnsignedSaturate,
    SignedToUnsigned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reduce {
    Add,
    AddLong,
    Max,
    Min,
}

#[derive(Clone, Copy)]
struct ThreeSame {
    op: Op2,
    vector: u32,
    scalar: u32,
    pair: bool,
}

const fn matches((mask, value): (u32, u32), word: u32) -> bool {
    word & mask == value
}

#[expect(clippy::inline_always)]
#[inline(always)]
pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if SCALAR.is_set(word) {
        return scalar(cx, word);
    }
    if matches(VECTOR_THREE_SAME, word) {
        three_same(cx, word, false)
    } else if matches(VECTOR_ACROSS, word) {
        across_lanes(cx, word)
    } else if matches(VECTOR_MISC, word) {
        two_register_misc(cx, word)
    } else if matches(VECTOR_DIFFERENT, word) {
        long::three_different(cx, word, false)
    } else if matches(VECTOR_SHIFT, word) {
        shift::shift_immediate(cx, word, false)
    } else if matches(VECTOR_INDEXED, word) {
        long::indexed(cx, word, false)
    } else {
        cx.illegal(word)
    }
}

fn scalar<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if matches(SCALAR_THREE_SAME, word) {
        three_same(cx, word, true)
    } else if matches(SCALAR_PAIRWISE, word) {
        scalar_pairwise(cx, word)
    } else if matches(SCALAR_MISC, word) {
        scalar_two_register_misc(cx, word)
    } else if matches(SCALAR_DIFFERENT, word) {
        long::three_different(cx, word, true)
    } else if matches(SCALAR_SHIFT, word) {
        shift::shift_immediate(cx, word, true)
    } else if matches(SCALAR_INDEXED, word) {
        long::indexed(cx, word, true)
    } else {
        cx.illegal(word)
    }
}

pub(super) fn set_qc<M: Memory>(cx: &mut Context<'_, M>, qc: bool) {
    if qc {
        cx.regs.fpsr |= FPSR_QC;
    }
}

const fn same(op: Op2, vector: u32, scalar: u32) -> ThreeSame {
    ThreeSame { op, vector, scalar, pair: false }
}

const fn paired(op: Op2, vector: u32) -> ThreeSame {
    ThreeSame { op, vector, scalar: SIZES_NONE, pair: true }
}

fn choose(unsigned: bool, if_unsigned: Op2, if_signed: Op2) -> Op2 {
    if unsigned { if_unsigned } else { if_signed }
}

fn three_same_info(unsigned: bool, opcode: u32) -> Option<ThreeSame> {
    let entry = match opcode {
        SAME_HADD => same(choose(unsigned, Op2::UnsignedHalvingAdd, Op2::SignedHalvingAdd), SIZES_NO_DOUBLE, SIZES_NONE),
        SAME_QADD => same(choose(unsigned, Op2::UnsignedSaturatingAdd, Op2::SignedSaturatingAdd), SIZES_ALL, SIZES_ALL),
        SAME_RHADD => same(
            choose(unsigned, Op2::UnsignedRoundingHalvingAdd, Op2::SignedRoundingHalvingAdd),
            SIZES_NO_DOUBLE,
            SIZES_NONE,
        ),
        SAME_HSUB => same(choose(unsigned, Op2::UnsignedHalvingSub, Op2::SignedHalvingSub), SIZES_NO_DOUBLE, SIZES_NONE),
        SAME_QSUB => same(choose(unsigned, Op2::UnsignedSaturatingSub, Op2::SignedSaturatingSub), SIZES_ALL, SIZES_ALL),
        SAME_CMGT => same(choose(unsigned, Op2::CompareHigher, Op2::CompareGreater), SIZES_ALL, SIZES_DOUBLE),
        SAME_CMGE => same(choose(unsigned, Op2::CompareHigherSame, Op2::CompareGreaterEqual), SIZES_ALL, SIZES_DOUBLE),
        SAME_SHL => same(choose(unsigned, Op2::UnsignedShift, Op2::SignedShift), SIZES_ALL, SIZES_DOUBLE),
        SAME_QSHL => same(
            choose(unsigned, Op2::UnsignedSaturatingShift, Op2::SignedSaturatingShift),
            SIZES_ALL,
            SIZES_ALL,
        ),
        SAME_RSHL => same(choose(unsigned, Op2::UnsignedRoundingShift, Op2::SignedRoundingShift), SIZES_ALL, SIZES_DOUBLE),
        SAME_QRSHL => same(
            choose(unsigned, Op2::UnsignedSaturatingRoundingShift, Op2::SignedSaturatingRoundingShift),
            SIZES_ALL,
            SIZES_ALL,
        ),
        SAME_MAX => same(choose(unsigned, Op2::UnsignedMax, Op2::SignedMax), SIZES_NO_DOUBLE, SIZES_NONE),
        SAME_MIN => same(choose(unsigned, Op2::UnsignedMin, Op2::SignedMin), SIZES_NO_DOUBLE, SIZES_NONE),
        SAME_ABD => same(choose(unsigned, Op2::UnsignedAbsDiff, Op2::SignedAbsDiff), SIZES_NO_DOUBLE, SIZES_NONE),
        SAME_ABA => same(
            choose(unsigned, Op2::UnsignedAbsDiffAccumulate, Op2::SignedAbsDiffAccumulate),
            SIZES_NO_DOUBLE,
            SIZES_NONE,
        ),
        SAME_ADD => same(choose(unsigned, Op2::Sub, Op2::Add), SIZES_ALL, SIZES_DOUBLE),
        SAME_CMTST => same(choose(unsigned, Op2::CompareEqual, Op2::CompareTest), SIZES_ALL, SIZES_DOUBLE),
        SAME_MLA => same(choose(unsigned, Op2::Mls, Op2::Mla), SIZES_NO_DOUBLE, SIZES_NONE),
        SAME_MUL => {
            if unsigned {
                same(Op2::Pmul, SIZES_BYTE, SIZES_NONE)
            } else {
                same(Op2::Mul, SIZES_NO_DOUBLE, SIZES_NONE)
            }
        }
        SAME_MAXP => paired(choose(unsigned, Op2::UnsignedMax, Op2::SignedMax), SIZES_NO_DOUBLE),
        SAME_MINP => paired(choose(unsigned, Op2::UnsignedMin, Op2::SignedMin), SIZES_NO_DOUBLE),
        SAME_QDMULH => same(
            choose(unsigned, Op2::RoundingDoublingMulHigh, Op2::DoublingMulHigh),
            SIZES_HALF_WORD,
            SIZES_HALF_WORD,
        ),
        SAME_ADDP if !unsigned => paired(Op2::Add, SIZES_ALL),
        _ => return None,
    };
    Some(entry)
}

fn pairwise<const BITS: u32>(op: Op2, n: &Quad, m: &Quad, lanes: u32) -> Quad {
    let (mut first, mut second) = (ZERO, ZERO);
    let half = lanes.wrapping_shr(1);
    let mut index = 0;
    while index < lane_total::<BITS>() {
        let slot = index.wrapping_add(index);
        let (low, high) = if index < half {
            (get::<BITS>(n, slot), get::<BITS>(n, slot.wrapping_add(1)))
        } else if index < lanes {
            let source = index.wrapping_sub(half).wrapping_add(index.wrapping_sub(half));
            (get::<BITS>(m, source), get::<BITS>(m, source.wrapping_add(1)))
        } else {
            (0, 0)
        };
        put::<BITS>(&mut first, index, low);
        put::<BITS>(&mut second, index, high);
        index = index.wrapping_add(1);
    }
    let mut qc = false;
    map2::<BITS>(op, (&first, &second, &ZERO), lanes, &mut qc)
}

fn lanewise<const BITS: u32>(op: Op2, operands: (&Quad, &Quad, &Quad), lanes: u32, qc: &mut bool) -> Quad {
    map2::<BITS>(op, operands, lanes, qc)
}

pub(super) fn map2_by_size(size: u32, op: Op2, operands: (&Quad, &Quad, &Quad), lanes: u32, qc: &mut bool) -> Quad {
    per_size!(size, lanewise(op, operands, lanes, qc))
}

fn three_same<M: Memory>(cx: &mut Context<'_, M>, word: u32, is_scalar: bool) -> Exit {
    let wide = WIDE.is_set(word);
    let size = SIZE.get(word);
    let opcode = THREE_SAME_OPCODE.get(word);
    if opcode >= FP_THREE_SAME_FIRST {
        return if is_scalar { fp::scalar_three_same(cx, word) } else { fp::three_same(cx, word) };
    }
    let Some(info) = three_same_info(UNSIGNED.is_set(word), opcode) else {
        return cx.illegal(word);
    };
    let allowed = if is_scalar { info.scalar } else { info.vector };
    if allowed.wrapping_shr(size) & 1 == 0 || (!is_scalar && size == SIZE_DOUBLE && !wide) {
        return cx.illegal(word);
    }
    let (n, m, destination) = (read(cx, rn(word)), read(cx, rm(word)), rd(word));
    let accumulator = read(cx, destination);
    let lanes = if is_scalar { 1 } else { lane_count(wide, size) };
    let mut qc = false;
    let result = if info.pair {
        per_size!(size, pairwise(info.op, &n, &m, lanes))
    } else {
        map2_by_size(size, info.op, (&n, &m, &accumulator), lanes, &mut qc)
    };
    write(cx, destination, result);
    set_qc(cx, qc);
    Exit::Next
}

fn reduce<const BITS: u32>(op: Reduce, wide: bool, unsigned: bool, n: &Quad) -> u64 {
    let total = lane_total::<BITS>();
    let used = if wide { total } else { total.wrapping_shr(1) };
    let mut result = get::<BITS>(n, 0);
    let mut index = 1;
    while index < used {
        let value = get::<BITS>(n, index);
        result = match op {
            Reduce::Add | Reduce::AddLong => result.wrapping_add(value) & ones(BITS),
            Reduce::Max => extremum::<BITS>(result, value, unsigned, true),
            Reduce::Min => extremum::<BITS>(result, value, unsigned, false),
        };
        index = index.wrapping_add(1);
    }
    result
}

fn extremum<const BITS: u32>(a: u64, b: u64, unsigned: bool, maximum: bool) -> u64 {
    let greater = if unsigned { a > b } else { signed::<BITS>(a) > signed::<BITS>(b) };
    if greater == maximum { a } else { b }
}

fn add_long<const BITS: u32, const WIDE_BITS: u32>(wide: bool, unsigned: bool, n: &Quad) -> u64 {
    let total = lane_total::<BITS>();
    let used = if wide { total } else { total.wrapping_shr(1) };
    let mut sum = 0_i128;
    let mut index = 0;
    while index < used {
        sum += exact::<BITS>(get::<BITS>(n, index), !unsigned);
        index = index.wrapping_add(1);
    }
    truncate_wide::<WIDE_BITS>(sum)
}

fn across_lanes<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let wide = WIDE.is_set(word);
    let unsigned = UNSIGNED.is_set(word);
    let size = SIZE.get(word);
    let opcode = MISC_OPCODE.get(word);
    if opcode == ACROSS_FP_MAXNM || opcode == ACROSS_FP_MAX {
        return fp::across_lanes(cx, word);
    }
    let reduction = match opcode {
        ACROSS_ADD if !unsigned => Reduce::Add,
        ACROSS_MAX => Reduce::Max,
        ACROSS_MIN => Reduce::Min,
        ACROSS_ADDL => Reduce::AddLong,
        _ => return cx.illegal(word),
    };
    let Some(width) = Narrow::of(size) else {
        return cx.illegal(word);
    };
    if size == SIZE_WORD && !wide {
        return cx.illegal(word);
    }
    let n = read(cx, rn(word));
    let result = if reduction == Reduce::AddLong {
        per_narrow!(width, add_long(wide, unsigned, &n))
    } else {
        per_size!(size, reduce(reduction, wide, unsigned, &n))
    };
    write_scalar(cx, rd(word), result);
    Exit::Next
}

fn scalar_pairwise<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    match MISC_OPCODE.get(word) {
        PAIRWISE_ADDP => {
            if UNSIGNED.is_set(word) || SIZE.get(word) != SIZE_DOUBLE {
                return cx.illegal(word);
            }
            let halves = read(cx, rn(word));
            write_scalar(cx, rd(word), halves[0].wrapping_add(halves[1]));
            Exit::Next
        }
        PAIRWISE_FP_MAXNM | PAIRWISE_FP_ADD | PAIRWISE_FP_MAX => fp::scalar_pairwise(cx, word),
        _ => cx.illegal(word),
    }
}

fn op1<const BITS: u32>(op: Op1, a: u64, accumulator: u64, qc: &mut bool) -> u64 {
    let value = signed::<BITS>(a);
    let mask = ones(BITS);
    match op {
        Op1::Cls => count_leading_sign_bits::<BITS>(a),
        Op1::Clz => count_leading_zeros::<BITS>(a),
        Op1::Cnt => u64::from(a.count_ones()),
        Op1::Not => !a & mask,
        Op1::Rbit => a.reverse_bits().wrapping_shr(u64::BITS.wrapping_sub(BITS)),
        Op1::SqAbs => saturate::<BITS>(i128::from(value).abs(), true, qc),
        Op1::SqNeg => saturate::<BITS>(-i128::from(value), true, qc),
        Op1::Abs => truncate::<BITS>(value.wrapping_abs()),
        Op1::Neg => 0_u64.wrapping_sub(a) & mask,
        Op1::CmGt0 => mask_if::<BITS>(value > 0),
        Op1::CmGe0 => mask_if::<BITS>(value >= 0),
        Op1::CmEq0 => mask_if::<BITS>(value == 0),
        Op1::CmLe0 => mask_if::<BITS>(value <= 0),
        Op1::CmLt0 => mask_if::<BITS>(value < 0),
        Op1::SuqAdd => saturate::<BITS>(exact::<BITS>(a, false) + exact::<BITS>(accumulator, true), true, qc),
        Op1::UsqAdd => saturate::<BITS>(exact::<BITS>(a, true) + exact::<BITS>(accumulator, false), false, qc),
        Op1::Urecpe => u64::from(unsigned_reciprocal_estimate(low_word(a))),
        Op1::Ursqrte => u64::from(unsigned_rsqrt_estimate(low_word(a))),
    }
}

fn map1<const BITS: u32>(op: Op1, (n, accumulator): (&Quad, &Quad), lanes: u32, qc: &mut bool) -> Quad {
    let mut result = ZERO;
    let mut index = 0;
    while index < lanes {
        put::<BITS>(&mut result, index, op1::<BITS>(op, get::<BITS>(n, index), get::<BITS>(accumulator, index), qc));
        index = index.wrapping_add(1);
    }
    result
}

fn map1_by_size(size: u32, op: Op1, operands: (&Quad, &Quad), lanes: u32, qc: &mut bool) -> Quad {
    per_size!(size, map1(op, operands, lanes, qc))
}

const fn misc_any_size(unsigned: bool, opcode: u32) -> Option<Op1> {
    match opcode {
        MISC_SUQADD => Some(if unsigned { Op1::UsqAdd } else { Op1::SuqAdd }),
        MISC_SQABS => Some(if unsigned { Op1::SqNeg } else { Op1::SqAbs }),
        MISC_CMGT => Some(if unsigned { Op1::CmGe0 } else { Op1::CmGt0 }),
        MISC_CMEQ => Some(if unsigned { Op1::CmLe0 } else { Op1::CmEq0 }),
        MISC_CMLT if !unsigned => Some(Op1::CmLt0),
        MISC_ABS => Some(if unsigned { Op1::Neg } else { Op1::Abs }),
        _ => None,
    }
}

fn narrow_lanes<const BITS: u32, const WIDE_BITS: u32>(mode: Narrowing, n: &Quad, lanes: u32, qc: &mut bool) -> u64 {
    let mut packed = [0_u64; 1];
    let mut index = 0;
    while index < lanes.min(lane_total::<WIDE_BITS>()) {
        let value = get::<WIDE_BITS>(n, index);
        let narrowed = match mode {
            Narrowing::Truncate => value & ones(BITS),
            Narrowing::SignedSaturate => narrow_saturate::<BITS, WIDE_BITS>(value, true, true, qc),
            Narrowing::UnsignedSaturate => narrow_saturate::<BITS, WIDE_BITS>(value, false, false, qc),
            Narrowing::SignedToUnsigned => narrow_saturate::<BITS, WIDE_BITS>(value, true, false, qc),
        };
        put::<BITS>(&mut packed, index, narrowed);
        index = index.wrapping_add(1);
    }
    packed[0]
}

fn add_pairs<const BITS: u32, const WIDE_BITS: u32>(
    (n, accumulator): (&Quad, &Quad),
    wide: bool,
    (signed_value, accumulate): (bool, bool),
) -> Quad {
    let mut result = ZERO;
    let used = if wide { lane_total::<BITS>() } else { lane_total::<BITS>().wrapping_shr(1) };
    let count = used / PAIR;
    let mut index = 0;
    while index < lane_total::<WIDE_BITS>() {
        let slot = index.wrapping_add(index);
        let pair = exact::<BITS>(get::<BITS>(n, slot), signed_value) + exact::<BITS>(get::<BITS>(n, slot.wrapping_add(1)), signed_value);
        let sum = truncate_wide::<WIDE_BITS>(pair);
        let value = if index >= count {
            0
        } else if accumulate {
            sum.wrapping_add(get::<WIDE_BITS>(accumulator, index)) & ones(WIDE_BITS)
        } else {
            sum
        };
        put::<WIDE_BITS>(&mut result, index, value);
        index = index.wrapping_add(1);
    }
    result
}

fn shift_long<const BITS: u32, const WIDE_BITS: u32>(n: &Quad, upper: bool) -> Quad {
    let source = [half_of(n, upper)];
    let mut result = ZERO;
    let mut index = 0;
    while index < lane_total::<WIDE_BITS>() {
        put::<WIDE_BITS>(&mut result, index, get::<BITS>(&source, index).wrapping_shl(BITS));
        index = index.wrapping_add(1);
    }
    result
}

fn narrow_to_register<M: Memory>(cx: &mut Context<'_, M>, word: u32, (n, wide): (&Quad, bool), qc: &mut bool) -> Exit {
    let unsigned = UNSIGNED.is_set(word);
    let Some(width) = Narrow::of(SIZE.get(word)) else {
        return cx.illegal(word);
    };
    let mode = if MISC_OPCODE.get(word) == MISC_XTN {
        if unsigned { Narrowing::SignedToUnsigned } else { Narrowing::Truncate }
    } else if unsigned {
        Narrowing::UnsignedSaturate
    } else {
        Narrowing::SignedSaturate
    };
    let lanes = HALF_REGISTER_BYTES.wrapping_shr(SIZE.get(word));
    let packed = per_narrow!(width, narrow_lanes(mode, n, lanes, qc));
    write_narrowed(cx, rd(word), wide, packed);
    Exit::Next
}

fn reverse_elements<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let opcode = MISC_OPCODE.get(word);
    let unsigned = UNSIGNED.is_set(word);
    let size = SIZE.get(word);
    if opcode == MISC_REV16 && unsigned {
        return cx.illegal(word);
    }
    let container = if opcode == MISC_REV16 {
        REV_CONTAINER_HALF
    } else if unsigned {
        REV_CONTAINER_WORD
    } else {
        REV_CONTAINER_DOUBLE
    };
    if size >= container {
        return cx.illegal(word);
    }
    let n = read(cx, rn(word));
    let result = swar::reverse(size, BITS_BYTE.wrapping_shl(container), &n);
    write_vector(cx, rd(word), WIDE.is_set(word), result);
    Exit::Next
}

fn add_pairs_instruction<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let Some(width) = Narrow::of(SIZE.get(word)) else {
        return cx.illegal(word);
    };
    let destination = rd(word);
    let n = read(cx, rn(word));
    let accumulator = read(cx, destination);
    let flags = (!UNSIGNED.is_set(word), MISC_OPCODE.get(word) == MISC_ADALP);
    let operands = (&n, &accumulator);
    let result = per_narrow!(width, add_pairs(operands, WIDE.is_set(word), flags));
    write(cx, destination, result);
    Exit::Next
}

fn lengthen<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let Some(width) = Narrow::of(SIZE.get(word)) else {
        return cx.illegal(word);
    };
    if !UNSIGNED.is_set(word) {
        return cx.illegal(word);
    }
    let n = read(cx, rn(word));
    let result = per_narrow!(width, shift_long(&n, WIDE.is_set(word)));
    write(cx, rd(word), result);
    Exit::Next
}

fn count_or_complement<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let (unsigned, size) = (UNSIGNED.is_set(word), SIZE.get(word));
    let op = if !unsigned && size == SIZE_BYTE {
        Op1::Cnt
    } else if unsigned && size == SIZE_BYTE {
        Op1::Not
    } else if unsigned && size == SIZE_HALF {
        Op1::Rbit
    } else {
        return cx.illegal(word);
    };
    let n = read(cx, rn(word));
    let mut qc = false;
    let lanes = lane_count(WIDE.is_set(word), SIZE_BYTE);
    let result = map1::<BITS_BYTE>(op, (&n, &ZERO), lanes, &mut qc);
    write(cx, rd(word), result);
    Exit::Next
}

fn estimate<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let size = SIZE.get(word);
    if size < SIZE_RECIP_FIRST_INTEGER {
        return fp::two_register_misc(cx, word);
    }
    if size == SIZE_DOUBLE {
        return cx.illegal(word);
    }
    let op = if UNSIGNED.is_set(word) { Op1::Ursqrte } else { Op1::Urecpe };
    let n = read(cx, rn(word));
    let mut qc = false;
    let result = map1::<BITS_WORD>(op, (&n, &ZERO), lane_count(WIDE.is_set(word), SIZE_WORD), &mut qc);
    write(cx, rd(word), result);
    Exit::Next
}

fn is_floating_misc(opcode: u32) -> bool {
    (MISC_FP_FIRST..=MISC_FP_LAST).contains(&opcode)
        || opcode == MISC_FP_NARROW
        || opcode == MISC_FP_LONG
        || (MISC_FP_CONVERT_FIRST..=MISC_FP_CONVERT_LAST).contains(&opcode)
        || (MISC_FP_ESTIMATE_FIRST..=MISC_FP_ESTIMATE_LAST).contains(&opcode)
}

fn two_register_misc<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let wide = WIDE.is_set(word);
    let size = SIZE.get(word);
    let opcode = MISC_OPCODE.get(word);
    let n = read(cx, rn(word));
    let destination = rd(word);
    let mut qc = false;
    if let Some(op) = misc_any_size(UNSIGNED.is_set(word), opcode) {
        if size == SIZE_DOUBLE && !wide {
            return cx.illegal(word);
        }
        let accumulator = read(cx, destination);
        let result = map1_by_size(size, op, (&n, &accumulator), lane_count(wide, size), &mut qc);
        write(cx, destination, result);
        set_qc(cx, qc);
        return Exit::Next;
    }
    match opcode {
        MISC_REV64 | MISC_REV16 => reverse_elements(cx, word),
        MISC_ADDLP | MISC_ADALP => add_pairs_instruction(cx, word),
        MISC_CLS => classify(cx, word),
        MISC_CNT => count_or_complement(cx, word),
        MISC_XTN | MISC_QXTN => {
            let exit = narrow_to_register(cx, word, (&n, wide), &mut qc);
            if exit == Exit::Next {
                set_qc(cx, qc);
            }
            exit
        }
        MISC_SHLL => lengthen(cx, word),
        MISC_RECIP => estimate(cx, word),
        _ if is_floating_misc(opcode) => fp::two_register_misc(cx, word),
        _ => cx.illegal(word),
    }
}

fn classify<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let size = SIZE.get(word);
    if size == SIZE_DOUBLE {
        return cx.illegal(word);
    }
    let op = if UNSIGNED.is_set(word) { Op1::Clz } else { Op1::Cls };
    let n = read(cx, rn(word));
    let mut qc = false;
    let result = map1_by_size(size, op, (&n, &ZERO), lane_count(WIDE.is_set(word), size), &mut qc);
    write(cx, rd(word), result);
    Exit::Next
}

fn scalar_narrow<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let unsigned = UNSIGNED.is_set(word);
    let opcode = MISC_OPCODE.get(word);
    let size = SIZE.get(word);
    if size == SIZE_DOUBLE || (opcode == MISC_XTN && !unsigned) {
        return cx.illegal(word);
    }
    let Some(width) = Narrow::of(size) else {
        return cx.illegal(word);
    };
    let mode = if opcode == MISC_XTN {
        Narrowing::SignedToUnsigned
    } else if unsigned {
        Narrowing::UnsignedSaturate
    } else {
        Narrowing::SignedSaturate
    };
    let n = read(cx, rn(word));
    let mut qc = false;
    let packed = per_narrow!(width, narrow_lanes(mode, &n, 1, &mut qc));
    write_scalar(cx, rd(word), packed);
    set_qc(cx, qc);
    Exit::Next
}

fn scalar_two_register_misc<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let size = SIZE.get(word);
    let opcode = MISC_OPCODE.get(word);
    let n = read(cx, rn(word));
    let destination = rd(word);
    if let Some(op) = misc_any_size(UNSIGNED.is_set(word), opcode) {
        let any_size = opcode == MISC_SUQADD || opcode == MISC_SQABS;
        if !any_size && size != SIZE_DOUBLE {
            return cx.illegal(word);
        }
        let mut qc = false;
        let accumulator = read(cx, destination);
        let result = map1_by_size(size, op, (&n, &accumulator), 1, &mut qc);
        write(cx, destination, result);
        set_qc(cx, qc);
        return Exit::Next;
    }
    match opcode {
        MISC_XTN | MISC_QXTN => scalar_narrow(cx, word),
        _ if (MISC_FP_FIRST..=MISC_FP_LAST).contains(&opcode) || opcode >= MISC_FP_SCALAR_FIRST => {
            fp::scalar_two_register_misc(cx, word)
        }
        _ => cx.illegal(word),
    }
}

#[cfg(test)]
mod tests {
    use super::super::lanes::BITS_HALF;
    use super::*;

    const SIGNED_BYTES: i32 = 128;

    fn reference(op: Op1, a: u8, d: u8) -> (u8, bool) {
        let signed_a = i32::from(a.cast_signed());
        let signed_d = i32::from(d.cast_signed());
        let saturate = |value: i32, signed_range: bool| -> (i32, bool) {
            let (low, high) = if signed_range { (-SIGNED_BYTES, SIGNED_BYTES - 1) } else { (0, 255) };
            (value.clamp(low, high), value < low || value > high)
        };
        let (value, flagged) = match op {
            Op1::Cls => (i32::try_from(count_leading_sign_bits::<BITS_BYTE>(u64::from(a))).unwrap(), false),
            Op1::Clz => (i32::try_from(a.leading_zeros()).unwrap(), false),
            Op1::Cnt => (i32::try_from(a.count_ones()).unwrap(), false),
            Op1::Not => (i32::from(!a), false),
            Op1::Rbit => (i32::from(a.reverse_bits()), false),
            Op1::SqAbs => saturate(signed_a.abs(), true),
            Op1::SqNeg => saturate(-signed_a, true),
            Op1::Abs => (signed_a.abs(), false),
            Op1::Neg => (-signed_a, false),
            Op1::CmGt0 => (if signed_a > 0 { 255 } else { 0 }, false),
            Op1::CmGe0 => (if signed_a >= 0 { 255 } else { 0 }, false),
            Op1::CmEq0 => (if signed_a == 0 { 255 } else { 0 }, false),
            Op1::CmLe0 => (if signed_a <= 0 { 255 } else { 0 }, false),
            Op1::CmLt0 => (if signed_a < 0 { 255 } else { 0 }, false),
            Op1::SuqAdd => saturate(i32::from(a) + signed_d, true),
            Op1::UsqAdd => saturate(signed_a + i32::from(d), false),
            Op1::Urecpe | Op1::Ursqrte => return (0, false),
        };
        (u8::try_from(value & 0xff).unwrap(), flagged)
    }

    #[test]
    fn two_register_ops_match_a_plain_model_on_every_byte() {
        let ops = [
            Op1::Cls, Op1::Clz, Op1::Cnt, Op1::Not, Op1::Rbit, Op1::SqAbs, Op1::SqNeg, Op1::Abs, Op1::Neg,
            Op1::CmGt0, Op1::CmGe0, Op1::CmEq0, Op1::CmLe0, Op1::CmLt0, Op1::SuqAdd, Op1::UsqAdd,
        ];
        for op in ops {
            for a in 0..=u8::MAX {
                for d in 0..=u8::MAX {
                    let mut qc = false;
                    let got = op1::<BITS_BYTE>(op, u64::from(a), u64::from(d), &mut qc);
                    assert_eq!((u8::try_from(got).unwrap(), qc), reference(op, a, d), "{op:?} {a:x} {d:x}");
                }
            }
        }
    }

    #[test]
    fn extremum_picks_the_requested_end_for_signed_and_unsigned() {
        assert_eq!(extremum::<BITS_BYTE>(0x80, 0x7f, false, true), 0x7f);
        assert_eq!(extremum::<BITS_BYTE>(0x80, 0x7f, true, true), 0x80);
        assert_eq!(extremum::<BITS_HALF>(0xffff, 1, false, false), 0xffff);
        assert_eq!(extremum::<BITS_BYTE>(0xaa, 0xaa, true, false), 0xaa);
    }

    #[test]
    fn long_sum_keeps_every_bit_of_the_exact_total() {
        let all_ones = [u64::MAX, u64::MAX];
        assert_eq!(add_long::<BITS_BYTE, BITS_HALF>(true, true, &all_ones), 16 * 255);
        assert_eq!(add_long::<BITS_BYTE, BITS_HALF>(true, false, &all_ones), 0xfff0);
        assert_eq!(add_long::<BITS_WORD, 64>(true, true, &all_ones), 4 * 0xffff_ffff);
    }
}
