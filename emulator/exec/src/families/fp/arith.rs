use kwemu_state::field::{low_word, ones};
use kwemu_state::flags::{C, N, V, Z};
use kwemu_state::status::{
    FPCR_AHP, FPCR_DN, FPCR_FZ, FPCR_RMODE_MASK, FPCR_RMODE_SHIFT, FPSR_DZC, FPSR_IDC, FPSR_IOC, FPSR_IXC, FPSR_OFC,
    FPSR_UFC,
};

use crate::shared::fpu::{self, DOUBLE, Format, HALF, TINY_HALF, Unpacked, shift_right_sticky, unpack};

pub const IOC: u32 = FPSR_IOC;
pub const DZC: u32 = FPSR_DZC;
pub const OFC: u32 = FPSR_OFC;
pub const UFC: u32 = FPSR_UFC;
pub const IXC: u32 = FPSR_IXC;
pub const IDC: u32 = FPSR_IDC;

const TOP_BIT: u32 = 63;
const WORD_BITS: u32 = 64;
const UNFLUSHED_ESTIMATE_LEAD: u64 = 256;
const RSQRT_ODD_LEAD: u64 = 128;
const ESTIMATE_MASK: u64 = 0xff;
const ESTIMATE_BITS: u32 = 8;
const ESTIMATE_INDEX_SHIFT: u32 = 44;
const RSQRT_ODD_INDEX_SHIFT: u32 = 45;
const FRACTION_TOP_SHIFT: u32 = 51;
const FRACTION_SECOND_SHIFT: u32 = 50;
const RECIP_NUMERATOR_SHIFT: u32 = 19;
const RSQRT_LIMIT_SHIFT: u32 = 28;
const RSQRT_START: u64 = 512;
const RSQRT_TABLE_SPLIT: u32 = 256;
const TWO_EXPONENT_FIELD: u64 = 2;
const IMMEDIATE_SIGN_BIT: u32 = 7;
const IMMEDIATE_EXPONENT_BIT: u32 = 6;
const IMMEDIATE_EXPONENT_TAIL_SHIFT: u32 = 4;
const IMMEDIATE_EXPONENT_TAIL_MASK: u32 = 3;
const IMMEDIATE_FRACTION_MASK: u32 = 15;
const IMMEDIATE_FRACTION_BITS: u32 = 4;
const IMMEDIATE_EXPONENT_FIXED_BITS: u32 = 3;
const IMMEDIATE_EXPONENT_RUN_SHIFT: u32 = 2;
const MAX_FIXED_SHIFT: i32 = 63;
const NEGATIVE_FRACTION_LIMIT: i32 = -1;
const RMODE_NEG_INF: u32 = 2;
const LEAD_BIT: i32 = 62;
const DENORMAL_DOUBLE_SHIFT: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rounding {
    TieEven,
    PosInf,
    NegInf,
    Zero,
    TieAway,
    Odd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedPoint {
    pub width: u32,
    pub fraction_bits: u32,
    pub unsigned: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operation {
    Add,
    Sub,
    Mul,
    Div,
    FusedMulAdd,
}

#[derive(Clone, Copy, Debug)]
struct Operands {
    x: u64,
    y: u64,
    z: u64,
}

#[derive(Clone, Copy, Debug)]
struct Packing {
    flush: bool,
    alternative_half: bool,
}

#[must_use]
pub const fn fpcr_rounding(fpcr: u32) -> Rounding {
    match fpcr.wrapping_shr(FPCR_RMODE_SHIFT) & FPCR_RMODE_MASK {
        0 => Rounding::TieEven,
        1 => Rounding::PosInf,
        RMODE_NEG_INF => Rounding::NegInf,
        _ => Rounding::Zero,
    }
}

const fn fpu_mode(rounding: Rounding) -> fpu::Rounding {
    match rounding {
        Rounding::TieEven => fpu::Rounding::TieEven,
        Rounding::PosInf => fpu::Rounding::Up,
        Rounding::NegInf => fpu::Rounding::Down,
        Rounding::Zero | Rounding::Odd => fpu::Rounding::TowardZero,
        Rounding::TieAway => fpu::Rounding::TieAway,
    }
}

const fn fpsr_bit(flags: u32, fpu_flag: u32, fpsr_flag: u32) -> u32 {
    if flags & fpu_flag != 0 { fpsr_flag } else { 0 }
}

#[must_use]
pub const fn fpsr_bits(flags: u32) -> u32 {
    fpsr_bit(flags, fpu::INVALID, IOC)
        | fpsr_bit(flags, fpu::DIVIDE_BY_ZERO, DZC)
        | fpsr_bit(flags, fpu::OVERFLOW, OFC)
        | fpsr_bit(flags, fpu::UNDERFLOW, UFC)
        | fpsr_bit(flags, fpu::INEXACT, IXC)
}

#[must_use]
pub const fn abs(format: Format, a: u64) -> u64 {
    a & !format.sign()
}

#[must_use]
pub const fn negate(format: Format, a: u64) -> u64 {
    a ^ format.sign()
}

fn flush_in(format: Format, x: u64, fpcr: u32, flags: &mut u32) -> u64 {
    if format == HALF || fpcr & FPCR_FZ == 0 || !format.is_denormal(x) {
        return x;
    }
    *flags |= IDC;
    x & format.sign()
}

#[must_use]
pub fn process_nan(format: Format, a: u64, fpcr: u32, flags: &mut u32) -> u64 {
    if a & format.quiet_bit() == 0 {
        *flags |= IOC;
    }
    if fpcr & FPCR_DN != 0 { format.default_nan() } else { a | format.quiet_bit() }
}

fn process_nans(format: Format, a: u64, b: u64, fpcr: u32, flags: &mut u32) -> Option<u64> {
    if !format.is_nan(a) && !format.is_nan(b) {
        return None;
    }
    let chosen = if format.is_signalling_nan(a) {
        a
    } else if format.is_signalling_nan(b) {
        b
    } else if format.is_nan(a) {
        a
    } else {
        b
    };
    Some(process_nan(format, chosen, fpcr, flags))
}

fn process_nans3(format: Format, operands: (u64, u64, u64), fpcr: u32, flags: &mut u32) -> u64 {
    let (first, second, third) = operands;
    let chosen = if format.is_signalling_nan(first) {
        first
    } else if format.is_signalling_nan(second) {
        second
    } else if format.is_signalling_nan(third) {
        third
    } else if format.is_nan(first) {
        first
    } else if format.is_nan(second) {
        second
    } else {
        third
    };
    process_nan(format, chosen, fpcr, flags)
}

#[expect(clippy::inline_always)]
#[inline(always)]
fn run(format: Format, operation: Operation, operands: Operands, rounding: fpu::Rounding, flags: &mut u32) -> u64 {
    let Operands { x, y, z } = operands;
    match operation {
        Operation::Add => fpu::add(format, x, y, rounding, flags),
        Operation::Sub => fpu::sub(format, x, y, rounding, flags),
        Operation::Mul => fpu::mul(format, x, y, rounding, flags),
        Operation::Div => fpu::div(format, x, y, rounding, flags),
        Operation::FusedMulAdd => fpu::fma(format, x, y, z, rounding, flags),
    }
}

#[expect(clippy::inline_always)]
#[inline(always)]
fn arith(format: Format, operation: Operation, operands: Operands, fpcr: u32, flags: &mut u32) -> u64 {
    let mut core_flags = 0;
    let mut result = run(format, operation, operands, fpu_mode(fpcr_rounding(fpcr)), &mut core_flags);
    if format.magnitude(result) <= format.smallest_normal() {
        result = tiny(format, operation, result, &mut core_flags, operands, fpcr);
    }
    *flags |= fpsr_bits(core_flags);
    result
}

fn was_tiny_before_rounding(
    format: Format,
    operation: Operation,
    magnitude: u64,
    core_flags: u32,
    operands: Operands,
) -> bool {
    if magnitude != format.smallest_normal() {
        return magnitude != 0 || core_flags & fpu::INEXACT != 0;
    }
    if core_flags & fpu::INEXACT == 0 {
        return false;
    }
    let mut discarded = 0;
    let truncated = run(format, operation, operands, fpu::Rounding::TowardZero, &mut discarded);
    format.magnitude(truncated) < format.smallest_normal()
}

fn tiny(
    format: Format,
    operation: Operation,
    result: u64,
    core_flags: &mut u32,
    operands: Operands,
    fpcr: u32,
) -> u64 {
    if !was_tiny_before_rounding(format, operation, format.magnitude(result), *core_flags, operands) {
        return result;
    }
    if fpcr & FPCR_FZ != 0 {
        *core_flags = fpu::UNDERFLOW;
        return result & format.sign();
    }
    if *core_flags & fpu::INEXACT != 0 {
        *core_flags |= fpu::UNDERFLOW;
    }
    result
}

#[expect(clippy::inline_always)]
#[inline(always)]
fn binary(
    format: Format,
    operation: Operation,
    (a, b): (u64, u64),
    fpcr: u32,
    flags: &mut u32,
) -> u64 {
    let x = flush_in(format, a, fpcr, flags);
    let y = flush_in(format, b, fpcr, flags);
    if let Some(nan) = process_nans(format, x, y, fpcr, flags) {
        return nan;
    }
    arith(format, operation, Operands { x, y, z: 0 }, fpcr, flags)
}

#[must_use]
#[expect(clippy::inline_always)]
#[inline(always)]
pub fn add(format: Format, a: u64, b: u64, fpcr: u32, flags: &mut u32) -> u64 {
    binary(format, Operation::Add, (a, b), fpcr, flags)
}

#[must_use]
#[expect(clippy::inline_always)]
#[inline(always)]
pub fn sub(format: Format, a: u64, b: u64, fpcr: u32, flags: &mut u32) -> u64 {
    binary(format, Operation::Sub, (a, b), fpcr, flags)
}

#[must_use]
#[expect(clippy::inline_always)]
#[inline(always)]
pub fn mul(format: Format, a: u64, b: u64, fpcr: u32, flags: &mut u32) -> u64 {
    binary(format, Operation::Mul, (a, b), fpcr, flags)
}

#[must_use]
#[expect(clippy::inline_always)]
#[inline(always)]
pub fn div(format: Format, a: u64, b: u64, fpcr: u32, flags: &mut u32) -> u64 {
    binary(format, Operation::Div, (a, b), fpcr, flags)
}

fn is_infinity_times_zero(format: Format, x: u64, y: u64) -> bool {
    (format.is_infinity(x) && format.is_zero(y)) || (format.is_zero(x) && format.is_infinity(y))
}

#[must_use]
pub fn mulx(format: Format, a: u64, b: u64, fpcr: u32, flags: &mut u32) -> u64 {
    let x = flush_in(format, a, fpcr, flags);
    let y = flush_in(format, b, fpcr, flags);
    if let Some(nan) = process_nans(format, x, y, fpcr, flags) {
        return nan;
    }
    if is_infinity_times_zero(format, x, y) {
        return ((x ^ y) & format.sign()) | two(format);
    }
    arith(format, Operation::Mul, Operands { x, y, z: 0 }, fpcr, flags)
}

#[must_use]
#[expect(clippy::inline_always)]
#[inline(always)]
pub fn mul_add(format: Format, addend: u64, op1: u64, op2: u64, fpcr: u32, flags: &mut u32) -> u64 {
    let a = flush_in(format, addend, fpcr, flags);
    let x = flush_in(format, op1, fpcr, flags);
    let y = flush_in(format, op2, fpcr, flags);
    if format.is_nan(a) || format.is_nan(x) || format.is_nan(y) {
        if format.is_quiet_nan(a) && is_infinity_times_zero(format, x, y) {
            *flags |= IOC;
            return format.default_nan();
        }
        return process_nans3(format, (a, x, y), fpcr, flags);
    }
    arith(format, Operation::FusedMulAdd, Operands { x, y, z: a }, fpcr, flags)
}

#[must_use]
pub fn sqrt(format: Format, a: u64, fpcr: u32, flags: &mut u32) -> u64 {
    let x = flush_in(format, a, fpcr, flags);
    if format.is_nan(x) {
        return process_nan(format, x, fpcr, flags);
    }
    let mut core_flags = 0;
    let result = fpu::sqrt(format, x, fpu_mode(fpcr_rounding(fpcr)), &mut core_flags);
    *flags |= fpsr_bits(core_flags);
    result
}

#[must_use]
pub fn greater_value(format: Format, x: u64, y: u64) -> bool {
    if format.is_zero(x) && format.is_zero(y) {
        return false;
    }
    let (x_negative, y_negative) = (format.is_negative(x), format.is_negative(y));
    if x_negative != y_negative {
        return y_negative;
    }
    let (x_magnitude, y_magnitude) = (format.magnitude(x), format.magnitude(y));
    if x_negative { x_magnitude < y_magnitude } else { x_magnitude > y_magnitude }
}

#[must_use]
pub fn max(format: Format, a: u64, b: u64, fpcr: u32, flags: &mut u32) -> u64 {
    let x = flush_in(format, a, fpcr, flags);
    let y = flush_in(format, b, fpcr, flags);
    if let Some(nan) = process_nans(format, x, y, fpcr, flags) {
        return nan;
    }
    if greater_value(format, x, y) {
        return x;
    }
    if greater_value(format, y, x) {
        return y;
    }
    x & y
}

#[must_use]
pub fn min(format: Format, a: u64, b: u64, fpcr: u32, flags: &mut u32) -> u64 {
    let x = flush_in(format, a, fpcr, flags);
    let y = flush_in(format, b, fpcr, flags);
    if let Some(nan) = process_nans(format, x, y, fpcr, flags) {
        return nan;
    }
    if greater_value(format, y, x) {
        return x;
    }
    if greater_value(format, x, y) {
        return y;
    }
    x | y
}

fn replace_quiet_nan(format: Format, x: u64, y: u64, loser: u64) -> (u64, u64) {
    if format.is_quiet_nan(x) && !format.is_quiet_nan(y) {
        (loser, y)
    } else if !format.is_quiet_nan(x) && format.is_quiet_nan(y) {
        (x, loser)
    } else {
        (x, y)
    }
}

#[must_use]
pub fn max_num(format: Format, a: u64, b: u64, fpcr: u32, flags: &mut u32) -> u64 {
    let (x, y) = replace_quiet_nan(format, a, b, format.sign() | format.infinity());
    max(format, x, y, fpcr, flags)
}

#[must_use]
pub fn min_num(format: Format, a: u64, b: u64, fpcr: u32, flags: &mut u32) -> u64 {
    let (x, y) = replace_quiet_nan(format, a, b, format.infinity());
    min(format, x, y, fpcr, flags)
}

#[must_use]
#[expect(clippy::inline_always)]
#[inline(always)]
pub fn compare(format: Format, a: u64, b: u64, signal: bool, fpcr: u32, flags: &mut u32) -> u32 {
    let x = flush_in(format, a, fpcr, flags);
    let y = flush_in(format, b, fpcr, flags);
    if format.is_nan(x) || format.is_nan(y) {
        if signal || format.is_signalling_nan(x) || format.is_signalling_nan(y) {
            *flags |= IOC;
        }
        return C | V;
    }
    if greater_value(format, x, y) {
        return C;
    }
    if greater_value(format, y, x) {
        return N;
    }
    Z | C
}

#[must_use]
pub fn compare_equal(format: Format, a: u64, b: u64, fpcr: u32, flags: &mut u32) -> bool {
    let x = flush_in(format, a, fpcr, flags);
    let y = flush_in(format, b, fpcr, flags);
    if format.is_nan(x) || format.is_nan(y) {
        if format.is_signalling_nan(x) || format.is_signalling_nan(y) {
            *flags |= IOC;
        }
        return false;
    }
    !greater_value(format, x, y) && !greater_value(format, y, x)
}

#[must_use]
pub fn compare_greater_equal(format: Format, a: u64, b: u64, fpcr: u32, flags: &mut u32) -> bool {
    let x = flush_in(format, a, fpcr, flags);
    let y = flush_in(format, b, fpcr, flags);
    if format.is_nan(x) || format.is_nan(y) {
        *flags |= IOC;
        return false;
    }
    !greater_value(format, y, x)
}

#[must_use]
pub fn compare_greater(format: Format, a: u64, b: u64, fpcr: u32, flags: &mut u32) -> bool {
    let x = flush_in(format, a, fpcr, flags);
    let y = flush_in(format, b, fpcr, flags);
    if format.is_nan(x) || format.is_nan(y) {
        *flags |= IOC;
        return false;
    }
    greater_value(format, x, y)
}

fn two(format: Format) -> u64 {
    format.one().wrapping_add(format.smallest_normal())
}

#[must_use]
pub fn recip_step(format: Format, a: u64, b: u64, fpcr: u32, flags: &mut u32) -> u64 {
    let x = flush_in(format, negate(format, a), fpcr, flags);
    let y = flush_in(format, b, fpcr, flags);
    if let Some(nan) = process_nans(format, x, y, fpcr, flags) {
        return nan;
    }
    if is_infinity_times_zero(format, x, y) {
        return two(format);
    }
    if format.is_infinity(x) || format.is_infinity(y) {
        return ((x ^ y) & format.sign()) | format.infinity();
    }
    arith(format, Operation::FusedMulAdd, Operands { x, y, z: two(format) }, fpcr, flags)
}

#[must_use]
pub fn rsqrt_step(format: Format, a: u64, b: u64, fpcr: u32, flags: &mut u32) -> u64 {
    let x = flush_in(format, negate(format, a), fpcr, flags);
    let y = flush_in(format, b, fpcr, flags);
    if let Some(nan) = process_nans(format, x, y, fpcr, flags) {
        return nan;
    }
    let three_halves = format.one() | format.quiet_bit();
    if is_infinity_times_zero(format, x, y) {
        return three_halves;
    }
    if format.is_infinity(x) || format.is_infinity(y) {
        return ((x ^ y) & format.sign()) | format.infinity();
    }
    let unit = format.smallest_normal();
    if format.exponent_field(y) >= TWO_EXPONENT_FIELD {
        return arith(
            format,
            Operation::FusedMulAdd,
            Operands { x, y: y.wrapping_sub(unit), z: three_halves },
            fpcr,
            flags,
        );
    }
    if format.exponent_field(x) >= TWO_EXPONENT_FIELD {
        return arith(
            format,
            Operation::FusedMulAdd,
            Operands { x: x.wrapping_sub(unit), y, z: three_halves },
            fpcr,
            flags,
        );
    }
    let near_three = format.one().wrapping_add(format.quiet_bit()).wrapping_add(unit);
    let result = arith(format, Operation::FusedMulAdd, Operands { x, y, z: near_three }, fpcr, flags);
    result.wrapping_sub(unit)
}

#[must_use]
pub const fn recip_estimate_int(a: u32) -> u32 {
    let x = a.wrapping_shl(1) | 1;
    let quotient = 1_u32.wrapping_shl(RECIP_NUMERATOR_SHIFT) / x;
    quotient.wrapping_add(1).wrapping_shr(1)
}

#[must_use]
pub fn rsqrt_estimate_int(a: u32) -> u32 {
    let x = if a < RSQRT_TABLE_SPLIT {
        u64::from(a.wrapping_shl(1) | 1)
    } else {
        u64::from(a.wrapping_shr(1).wrapping_shl(1) | 1).wrapping_shl(1)
    };
    let limit = 1_u64.wrapping_shl(RSQRT_LIMIT_SHIFT);
    let mut estimate = RSQRT_START;
    while x.wrapping_mul(estimate.wrapping_add(1)).wrapping_mul(estimate.wrapping_add(1)) < limit {
        estimate = estimate.wrapping_add(1);
    }
    low_word(estimate.wrapping_add(1).wrapping_shr(1))
}

fn double_fraction(format: Format, x: u64) -> u64 {
    (x & format.fraction_mask()).wrapping_shl(DOUBLE.fraction_bits().wrapping_sub(format.fraction_bits()))
}

fn pack_estimate(format: Format, negative: bool, exponent: i32, fraction: u64) -> u64 {
    let field = u64::from(exponent.cast_unsigned()).wrapping_shl(format.fraction_bits());
    let packed = field | fraction.wrapping_shr(DOUBLE.fraction_bits().wrapping_sub(format.fraction_bits()));
    format.signed(negative, packed)
}

fn recip_overflow(format: Format, negative: bool, fpcr: u32, flags: &mut u32) -> u64 {
    *flags |= OFC | IXC;
    let to_infinity = match fpcr_rounding(fpcr) {
        Rounding::TieEven => true,
        Rounding::PosInf => !negative,
        Rounding::NegInf => negative,
        _ => false,
    };
    format.signed(negative, if to_infinity { format.infinity() } else { format.largest_finite() })
}

#[must_use]
pub fn recip_estimate(format: Format, a: u64, fpcr: u32, flags: &mut u32) -> u64 {
    let x = flush_in(format, a, fpcr, flags);
    let negative = format.is_negative(x);
    if format.is_nan(x) {
        return process_nan(format, x, fpcr, flags);
    }
    if format.is_infinity(x) {
        return format.signed(negative, 0);
    }
    if format.is_zero(x) {
        *flags |= DZC;
        return format.signed(negative, format.infinity());
    }
    let field = format.signed_exponent_field(x);
    let bias = format.bias();
    let mut fraction = double_fraction(format, x);
    if field == 0 && fraction.wrapping_shr(FRACTION_SECOND_SHIFT) == 0 {
        return recip_overflow(format, negative, fpcr, flags);
    }
    if fpcr & FPCR_FZ != 0 && field >= bias.wrapping_shl(1).wrapping_sub(1) {
        *flags |= UFC;
        return format.signed(negative, 0);
    }
    let mut exponent = field;
    let fraction_mask = DOUBLE.fraction_mask();
    if exponent == 0 {
        if fraction.wrapping_shr(FRACTION_TOP_SHIFT) == 0 {
            exponent = -1;
            fraction = fraction.wrapping_shl(DENORMAL_DOUBLE_SHIFT) & fraction_mask;
        } else {
            fraction = fraction.wrapping_shl(1) & fraction_mask;
        }
    }
    let estimate = recip_estimate_int(low_word(UNFLUSHED_ESTIMATE_LEAD | fraction.wrapping_shr(ESTIMATE_INDEX_SHIFT)));
    let mut result_exponent = bias.wrapping_shl(1).wrapping_sub(1).wrapping_sub(exponent);
    let mut result_fraction = (u64::from(estimate) & ESTIMATE_MASK).wrapping_shl(ESTIMATE_INDEX_SHIFT);
    if result_exponent == 0 {
        result_fraction = 1_u64.wrapping_shl(FRACTION_TOP_SHIFT) | result_fraction.wrapping_shr(1);
    } else if result_exponent == NEGATIVE_FRACTION_LIMIT {
        result_fraction = 1_u64.wrapping_shl(FRACTION_SECOND_SHIFT) | result_fraction.wrapping_shr(DENORMAL_DOUBLE_SHIFT);
        result_exponent = 0;
    }
    pack_estimate(format, negative, result_exponent, result_fraction)
}

#[must_use]
pub fn rsqrt_estimate(format: Format, a: u64, fpcr: u32, flags: &mut u32) -> u64 {
    let x = flush_in(format, a, fpcr, flags);
    if format.is_nan(x) {
        return process_nan(format, x, fpcr, flags);
    }
    if format.is_zero(x) {
        *flags |= DZC;
        return format.signed(format.is_negative(x), format.infinity());
    }
    if format.is_negative(x) {
        *flags |= IOC;
        return format.default_nan();
    }
    if format.is_infinity(x) {
        return 0;
    }
    let mut exponent = format.signed_exponent_field(x);
    let mut fraction = double_fraction(format, x);
    if exponent == 0 {
        while fraction.wrapping_shr(FRACTION_TOP_SHIFT) == 0 {
            fraction = fraction.wrapping_shl(1);
            exponent = exponent.wrapping_sub(1);
        }
        fraction = fraction.wrapping_shl(1) & DOUBLE.fraction_mask();
    }
    let scaled = if exponent & 1 == 0 {
        UNFLUSHED_ESTIMATE_LEAD | fraction.wrapping_shr(ESTIMATE_INDEX_SHIFT)
    } else {
        RSQRT_ODD_LEAD | fraction.wrapping_shr(RSQRT_ODD_INDEX_SHIFT)
    };
    let bias = format.bias();
    let result_exponent = bias.wrapping_shl(1).wrapping_add(bias).wrapping_sub(1).wrapping_sub(exponent).wrapping_shr(1);
    let estimate = u64::from(rsqrt_estimate_int(low_word(scaled))) & ESTIMATE_MASK;
    let field = u64::from(result_exponent.cast_unsigned()).wrapping_shl(format.fraction_bits());
    field | estimate.wrapping_shl(format.fraction_bits().wrapping_sub(ESTIMATE_BITS))
}

#[must_use]
pub fn recip_exponent(format: Format, a: u64, fpcr: u32, flags: &mut u32) -> u64 {
    flush_in(format, a, fpcr, flags);
    if format.is_nan(a) {
        return process_nan(format, a, fpcr, flags);
    }
    let field = format.exponent_field(a);
    let result = if field == 0 {
        format.max_exponent_field().wrapping_sub(1)
    } else {
        !field & format.max_exponent_field()
    };
    format.signed(format.is_negative(a), result.wrapping_shl(format.fraction_bits()))
}

fn rounds_up(rounding: Rounding, negative: bool, lsb: u64, remainder: u64, half: u64) -> bool {
    match rounding {
        Rounding::TieEven => remainder > half || (remainder == half && lsb & 1 != 0),
        Rounding::PosInf => !negative && remainder != 0,
        Rounding::NegInf => negative && remainder != 0,
        Rounding::Zero | Rounding::Odd => false,
        Rounding::TieAway => remainder >= half,
    }
}

fn overflows_to_infinity(rounding: Rounding, negative: bool) -> bool {
    match rounding {
        Rounding::TieEven | Rounding::TieAway => true,
        Rounding::PosInf => !negative,
        Rounding::NegInf => negative,
        Rounding::Zero | Rounding::Odd => false,
    }
}

fn round_arm(
    format: Format,
    negative: bool,
    scaled: (i32, u64),
    rounding: Rounding,
    packing: Packing,
    flags: &mut u32,
) -> u64 {
    let (exponent, significand) = scaled;
    let dropped = format.dropped_bits();
    let remainder_mask = 1_u64.wrapping_shl(dropped).wrapping_sub(1);
    let half = 1_u64.wrapping_shl(dropped.wrapping_sub(1));
    let mut biased = exponent.wrapping_add(format.bias());
    if biased < 1 {
        return round_subnormal(format, negative, (biased, significand), rounding, packing.flush, flags);
    }
    let mut kept = significand.wrapping_shr(dropped);
    let remainder = significand & remainder_mask;
    if rounds_up(rounding, negative, kept, remainder, half) {
        kept = kept.wrapping_add(1);
    }
    if kept.wrapping_shr(format.fraction_bits().wrapping_add(1)) != 0 {
        kept = kept.wrapping_shr(1);
        biased = biased.wrapping_add(1);
    }
    if rounding == Rounding::Odd && remainder != 0 {
        kept |= 1;
    }
    let field = u64::from(biased.cast_unsigned());
    if packing.alternative_half {
        if field > format.max_exponent_field() {
            *flags |= IOC;
            return format.signed(negative, format.sign().wrapping_sub(1));
        }
    } else if field >= format.max_exponent_field() {
        *flags |= OFC | IXC;
        let magnitude =
            if overflows_to_infinity(rounding, negative) { format.infinity() } else { format.largest_finite() };
        return format.signed(negative, magnitude);
    }
    if remainder != 0 {
        *flags |= IXC;
    }
    format.signed(negative, field.wrapping_shl(format.fraction_bits()) | (kept & format.fraction_mask()))
}

fn round_subnormal(
    format: Format,
    negative: bool,
    scaled: (i32, u64),
    rounding: Rounding,
    flush: bool,
    flags: &mut u32,
) -> u64 {
    if flush {
        *flags |= UFC;
        return format.signed(negative, 0);
    }
    let (biased, significand) = scaled;
    let dropped = format.dropped_bits();
    let remainder_mask = 1_u64.wrapping_shl(dropped).wrapping_sub(1);
    let half = 1_u64.wrapping_shl(dropped.wrapping_sub(1));
    let shift = 1_i32.wrapping_sub(biased).cast_unsigned().min(WORD_BITS);
    let shifted = shift_right_sticky(significand, shift);
    let mut kept = shifted.wrapping_shr(dropped);
    let remainder = shifted & remainder_mask;
    if remainder != 0 {
        *flags |= UFC | IXC;
    }
    if rounds_up(rounding, negative, kept, remainder, half) {
        kept = kept.wrapping_add(1);
    }
    if rounding == Rounding::Odd && remainder != 0 {
        kept |= 1;
    }
    format.signed(negative, kept)
}

#[must_use]
pub fn round_int(format: Format, a: u64, rounding: Rounding, exact: bool, fpcr: u32, flags: &mut u32) -> u64 {
    let x = flush_in(format, a, fpcr, flags);
    if format.is_nan(x) {
        return process_nan(format, x, fpcr, flags);
    }
    let mut core_flags = 0;
    let result = fpu::round_to_integral(format, x, fpu_mode(rounding), exact, &mut core_flags);
    *flags |= fpsr_bits(core_flags);
    result
}

fn convert_nan(to: Format, from: Format, a: u64) -> u64 {
    let fraction = a & from.quiet_bit().wrapping_sub(1);
    let moved = if to.fraction_bits() >= from.fraction_bits() {
        fraction.wrapping_shl(to.fraction_bits().wrapping_sub(from.fraction_bits()))
    } else {
        fraction.wrapping_shr(from.fraction_bits().wrapping_sub(to.fraction_bits()))
    };
    to.signed(from.is_negative(a), to.infinity() | to.quiet_bit() | moved)
}

#[must_use]
pub fn convert(to: Format, from: Format, a: u64, rounding: Rounding, fpcr: u32, flags: &mut u32) -> u64 {
    let alternative = fpcr & FPCR_AHP != 0;
    let from_alternative = from == HALF && alternative;
    let to_alternative = to == HALF && alternative;
    let x = flush_in(from, a, fpcr, flags);
    let negative = from.is_negative(x);
    if !from_alternative && from.is_nan(x) {
        if from.is_signalling_nan(x) || to_alternative {
            *flags |= IOC;
        }
        if to_alternative {
            return to.signed(negative, 0);
        }
        if fpcr & FPCR_DN != 0 {
            return to.default_nan();
        }
        return convert_nan(to, from, x);
    }
    if !from_alternative && from.is_infinity(x) {
        if to_alternative {
            *flags |= IOC;
            return to.signed(negative, to.sign().wrapping_sub(1));
        }
        return to.signed(negative, to.infinity());
    }
    if from.is_zero(x) {
        return to.signed(negative, 0);
    }
    let value = unpack(from, x);
    let packing = Packing { flush: to != HALF && fpcr & FPCR_FZ != 0, alternative_half: to_alternative };
    round_arm(to, value.negative, (value.exponent, value.significand), rounding, packing, flags)
}

fn saturated(target: FixedPoint, negative: bool) -> u64 {
    let mask = ones(target.width);
    let signed_max = mask.wrapping_shr(1);
    match (target.unsigned, negative) {
        (true, true) => 0,
        (true, false) => mask,
        (false, true) => signed_max.wrapping_add(1),
        (false, false) => signed_max,
    }
}

fn scaled_integer(value: Unpacked, exponent: i32) -> (u64, u64, u64) {
    if exponent >= LEAD_BIT {
        let whole = value.significand.wrapping_shl(exponent.wrapping_sub(LEAD_BIT).cast_unsigned());
        return (whole, 0, TINY_HALF);
    }
    if exponent >= NEGATIVE_FRACTION_LIMIT {
        let shift = LEAD_BIT.wrapping_sub(exponent).cast_unsigned();
        let remainder = value.significand & 1_u64.wrapping_shl(shift).wrapping_sub(1);
        return (value.significand.wrapping_shr(shift), remainder, 1_u64.wrapping_shl(shift.wrapping_sub(1)));
    }
    (0, 1, TINY_HALF)
}

#[must_use]
#[expect(clippy::inline_always)]
#[inline(always)]
pub fn to_fixed(format: Format, a: u64, target: FixedPoint, rounding: Rounding, fpcr: u32, flags: &mut u32) -> u64 {
    let mask = ones(target.width);
    let signed_max = mask.wrapping_shr(1);
    let x = flush_in(format, a, fpcr, flags);
    let negative = format.is_negative(x);
    if format.is_nan(x) {
        *flags |= IOC;
        return 0;
    }
    let saturation = saturated(target, negative);
    if format.is_infinity(x) {
        *flags |= IOC;
        return saturation;
    }
    if format.is_zero(x) {
        return 0;
    }
    let value = unpack(format, x);
    let exponent = value.exponent.wrapping_add(target.fraction_bits.cast_signed());
    if exponent > MAX_FIXED_SHIFT {
        *flags |= IOC;
        return saturation;
    }
    let (whole, remainder, half) = scaled_integer(value, exponent);
    let magnitude = whole.wrapping_add(u64::from(rounds_up(rounding, negative, whole, remainder, half)));
    let over = if target.unsigned {
        (negative && magnitude != 0) || magnitude > mask
    } else {
        magnitude > signed_max.wrapping_add(u64::from(negative))
    };
    if over {
        *flags |= IOC;
        return saturation;
    }
    if remainder != 0 {
        *flags |= IXC;
    }
    (if negative { 0_u64.wrapping_sub(magnitude) } else { magnitude }) & mask
}

#[must_use]
#[expect(clippy::inline_always)]
#[inline(always)]
pub fn from_fixed(format: Format, v: u64, source: FixedPoint, rounding: Rounding, fpcr: u32, flags: &mut u32) -> u64 {
    let mask = ones(source.width);
    let x = v & mask;
    let negative = !source.unsigned && x.wrapping_shr(source.width.wrapping_sub(1)) & 1 != 0;
    let magnitude = if negative { 0_u64.wrapping_sub(x) & mask } else { x };
    if magnitude == 0 {
        return 0;
    }
    let lead_zeros = magnitude.leading_zeros();
    let exponent =
        TOP_BIT.cast_signed().wrapping_sub(lead_zeros.cast_signed()).wrapping_sub(source.fraction_bits.cast_signed());
    let significand = if lead_zeros == 0 {
        shift_right_sticky(magnitude, 1)
    } else {
        magnitude.wrapping_shl(lead_zeros.wrapping_sub(1))
    };
    let packing = Packing { flush: format != HALF && fpcr & FPCR_FZ != 0, alternative_half: format == HALF && fpcr & FPCR_AHP != 0 };
    round_arm(format, negative, (exponent, significand), rounding, packing, flags)
}

#[must_use]
pub fn expand_immediate(format: Format, imm8: u32) -> u64 {
    let exponent_bits = format.exponent_bits();
    let top = imm8.wrapping_shr(IMMEDIATE_EXPONENT_BIT) & 1;
    let run = if top != 0 {
        1_u64.wrapping_shl(exponent_bits.wrapping_sub(IMMEDIATE_EXPONENT_FIXED_BITS)).wrapping_sub(1)
    } else {
        0
    };
    let tail = u64::from(imm8.wrapping_shr(IMMEDIATE_EXPONENT_TAIL_SHIFT) & IMMEDIATE_EXPONENT_TAIL_MASK);
    let exponent = (u64::from(top ^ 1)).wrapping_shl(exponent_bits.wrapping_sub(1))
        | run.wrapping_shl(IMMEDIATE_EXPONENT_RUN_SHIFT)
        | tail;
    let negative = imm8.wrapping_shr(IMMEDIATE_SIGN_BIT) != 0;
    let fraction = u64::from(imm8 & IMMEDIATE_FRACTION_MASK)
        .wrapping_shl(format.fraction_bits().wrapping_sub(IMMEDIATE_FRACTION_BITS));
    format.signed(negative, exponent.wrapping_shl(format.fraction_bits()) | fraction)
}
