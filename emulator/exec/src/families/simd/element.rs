use kwemu_state::field::{BYTE_BITS, DOUBLE_WORD_BITS, low_double, ones, sign_extend};

use super::halves::{HalfFn, Halves, LaneFn, PerLane, map_quad};
use super::lanes::Quad;
use super::swar;
use crate::families::fp::arith::{recip_estimate_int, rsqrt_estimate_int};

const RECIP_LEAD_SHIFT: u32 = 31;
const ESTIMATE_SHIFT: u32 = 23;
const RSQRT_LEAD_SHIFT: u32 = 30;
const SATURATED_ESTIMATE: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op2 {
    Add,
    Sub,
    Mul,
    Mla,
    Mls,
    Pmul,
    SignedHalvingAdd,
    UnsignedHalvingAdd,
    SignedRoundingHalvingAdd,
    UnsignedRoundingHalvingAdd,
    SignedHalvingSub,
    UnsignedHalvingSub,
    SignedSaturatingAdd,
    UnsignedSaturatingAdd,
    SignedSaturatingSub,
    UnsignedSaturatingSub,
    CompareGreater,
    CompareHigher,
    CompareGreaterEqual,
    CompareHigherSame,
    CompareEqual,
    CompareTest,
    SignedShift,
    UnsignedShift,
    SignedSaturatingShift,
    UnsignedSaturatingShift,
    SignedRoundingShift,
    UnsignedRoundingShift,
    SignedSaturatingRoundingShift,
    UnsignedSaturatingRoundingShift,
    SignedMax,
    UnsignedMax,
    SignedMin,
    UnsignedMin,
    SignedAbsDiff,
    UnsignedAbsDiff,
    SignedAbsDiffAccumulate,
    UnsignedAbsDiffAccumulate,
    DoublingMulHigh,
    RoundingDoublingMulHigh,
}

#[must_use]
pub fn signed<const BITS: u32>(value: u64) -> i64 {
    sign_extend(value, BITS).cast_signed()
}

#[must_use]
pub fn truncate<const BITS: u32>(value: i64) -> u64 {
    value.cast_unsigned() & ones(BITS)
}

#[must_use]
pub fn truncate_wide<const BITS: u32>(value: i128) -> u64 {
    low_double(value.cast_unsigned()) & ones(BITS)
}

#[must_use]
pub fn exact<const BITS: u32>(value: u64, signed_value: bool) -> i128 {
    if signed_value { i128::from(signed::<BITS>(value)) } else { i128::from(value) }
}

#[must_use]
pub fn mask_if<const BITS: u32>(condition: bool) -> u64 {
    if condition { ones(BITS) } else { 0 }
}

fn bounds(bits: u32, signed_range: bool) -> (i128, i128) {
    if signed_range {
        let high = i128::from(ones(bits.wrapping_sub(1)));
        (-high - 1, high)
    } else {
        (0, i128::from(ones(bits)))
    }
}

pub fn saturate<const BITS: u32>(value: i128, signed_range: bool, qc: &mut bool) -> u64 {
    let (low, high) = bounds(BITS, signed_range);
    if value < low {
        *qc = true;
        return truncate_wide::<BITS>(low);
    }
    if value > high {
        *qc = true;
        return truncate_wide::<BITS>(high);
    }
    truncate_wide::<BITS>(value)
}

fn saturated_left_signed<const BITS: u32>(a: u64, amount: u32, qc: &mut bool) -> u64 {
    if amount < BITS {
        let shifted = a.wrapping_shl(amount) & ones(BITS);
        if signed::<BITS>(shifted).wrapping_shr(amount) == signed::<BITS>(a) {
            return shifted;
        }
    }
    *qc = true;
    if signed::<BITS>(a) < 0 { 1_u64.wrapping_shl(BITS.wrapping_sub(1)) } else { ones(BITS.wrapping_sub(1)) }
}

fn saturated_left_unsigned<const BITS: u32>(a: u64, amount: u32, qc: &mut bool) -> u64 {
    if amount < BITS {
        let shifted = a.wrapping_shl(amount) & ones(BITS);
        if shifted.wrapping_shr(amount) == a {
            return shifted;
        }
    }
    *qc = true;
    ones(BITS)
}

pub fn shift_left<const BITS: u32>(a: u64, amount: u32, mode: (bool, bool), qc: &mut bool) -> u64 {
    let (signed_value, saturating) = mode;
    if !saturating {
        return if amount >= BITS { 0 } else { a.wrapping_shl(amount) & ones(BITS) };
    }
    if a == 0 || amount == 0 {
        return a;
    }
    if signed_value {
        saturated_left_signed::<BITS>(a, amount, qc)
    } else {
        saturated_left_unsigned::<BITS>(a, amount, qc)
    }
}

fn shift_right_signed<const BITS: u32>(a: u64, amount: u32, round: bool) -> u64 {
    let value = signed::<BITS>(a);
    let mut quotient = if amount >= BITS {
        if value < 0 { -1 } else { 0 }
    } else {
        value.wrapping_shr(amount)
    };
    if round {
        let previous = amount.wrapping_sub(1);
        let carry = if previous >= BITS { value < 0 } else { value.wrapping_shr(previous) & 1 != 0 };
        quotient = quotient.wrapping_add(i64::from(carry));
    }
    truncate::<BITS>(quotient)
}

fn shift_right_unsigned<const BITS: u32>(a: u64, amount: u32, round: bool) -> u64 {
    let mut quotient = if amount >= BITS { 0 } else { a.wrapping_shr(amount) };
    let previous = amount.wrapping_sub(1);
    if round && previous < BITS && a.wrapping_shr(previous) & 1 != 0 {
        quotient = quotient.wrapping_add(1);
    }
    quotient
}

#[must_use]
pub fn shift_right<const BITS: u32>(a: u64, amount: u32, signed_value: bool, round: bool) -> u64 {
    if signed_value {
        shift_right_signed::<BITS>(a, amount, round)
    } else {
        shift_right_unsigned::<BITS>(a, amount, round)
    }
}

pub fn shift_register<const BITS: u32>(a: u64, b: u64, mode: (bool, bool, bool), qc: &mut bool) -> u64 {
    let (signed_value, round, saturating) = mode;
    let amount = i8::from_le_bytes([b.to_le_bytes()[0]]);
    if amount >= 0 {
        shift_left::<BITS>(a, u32::from(amount.cast_unsigned()), (signed_value, saturating), qc)
    } else {
        shift_right::<BITS>(a, u32::from(amount.unsigned_abs()), signed_value, round)
    }
}

fn halve<const BITS: u32>(a: u64, b: u64, signed_value: bool, round: bool, subtract: bool) -> u64 {
    let (x, y) = (exact::<BITS>(a, signed_value), exact::<BITS>(b, signed_value));
    let total = if subtract { x - y } else { x + y + i128::from(round) };
    truncate_wide::<BITS>(total.wrapping_shr(1))
}

#[must_use]
pub fn abs_diff<const BITS: u32>(a: u64, b: u64, signed_value: bool) -> i128 {
    let difference = exact::<BITS>(a, signed_value) - exact::<BITS>(b, signed_value);
    if difference < 0 { -difference } else { difference }
}

fn abs_diff_low<const BITS: u32>(a: u64, b: u64, signed_value: bool) -> u64 {
    truncate_wide::<BITS>(abs_diff::<BITS>(a, b, signed_value))
}

const ROUNDING_SHIFT: u32 = 2;
const DOUBLING_SHIFT: u32 = 1;

pub fn doubling_mul_high<const BITS: u32>(a: u64, b: u64, round: bool, qc: &mut bool) -> u64 {
    let product = signed::<BITS>(a).wrapping_mul(signed::<BITS>(b));
    let rounding = if round { 1_i64.wrapping_shl(BITS.wrapping_sub(ROUNDING_SHIFT)) } else { 0 };
    let shifted = product.wrapping_add(rounding).wrapping_shr(BITS.wrapping_sub(DOUBLING_SHIFT));
    saturate::<BITS>(i128::from(shifted), true, qc)
}

pub fn doubling_mul_long<const BITS: u32, const WIDE: u32>(a: u64, b: u64, qc: &mut bool) -> u64 {
    let product = i128::from(signed::<BITS>(a).wrapping_mul(signed::<BITS>(b)));
    saturate::<WIDE>(product + product, true, qc)
}

pub fn doubling_mul_accumulate<const BITS: u32, const WIDE: u32>(
    accumulator: u64,
    operands: (u64, u64),
    subtract: bool,
    qc: &mut bool,
) -> u64 {
    let product = exact::<WIDE>(doubling_mul_long::<BITS, WIDE>(operands.0, operands.1, qc), true);
    let base = exact::<WIDE>(accumulator, true);
    saturate::<WIDE>(if subtract { base - product } else { base + product }, true, qc)
}

#[must_use]
pub fn polynomial_multiply_byte(a: u64, b: u64) -> u64 {
    let mut result = 0_u64;
    let mut bit = 0;
    while bit < BYTE_BITS {
        if b.wrapping_shr(bit) & 1 != 0 {
            result ^= a.wrapping_shl(bit);
        }
        bit = bit.wrapping_add(1);
    }
    result
}

#[must_use]
pub fn count_leading_sign_bits<const BITS: u32>(a: u64) -> u64 {
    let folded = a ^ (signed::<BITS>(a).wrapping_shr(1).cast_unsigned() & ones(BITS));
    count_leading_zeros::<BITS>(folded).wrapping_sub(1)
}

#[must_use]
pub fn count_leading_zeros<const BITS: u32>(a: u64) -> u64 {
    u64::from(a.leading_zeros().wrapping_sub(u64::BITS.wrapping_sub(BITS)))
}

#[must_use]
pub fn unsigned_reciprocal_estimate(a: u32) -> u32 {
    if a.wrapping_shr(RECIP_LEAD_SHIFT) == 0 {
        return SATURATED_ESTIMATE;
    }
    recip_estimate_int(a.wrapping_shr(ESTIMATE_SHIFT)).wrapping_shl(ESTIMATE_SHIFT)
}

#[must_use]
pub fn unsigned_rsqrt_estimate(a: u32) -> u32 {
    if a.wrapping_shr(RSQRT_LEAD_SHIFT) == 0 {
        return SATURATED_ESTIMATE;
    }
    rsqrt_estimate_int(a.wrapping_shr(ESTIMATE_SHIFT)).wrapping_shl(ESTIMATE_SHIFT)
}

pub fn narrow_saturate<const BITS: u32, const WIDE: u32>(
    value: u64,
    source_signed: bool,
    destination_signed: bool,
    qc: &mut bool,
) -> u64 {
    saturate::<BITS>(exact::<WIDE>(value, source_signed), destination_signed, qc)
}

fn shift_op<const BITS: u32>(op: Op2, a: u64, b: u64, qc: &mut bool) -> u64 {
    match op {
        Op2::SignedShift => shift_register::<BITS>(a, b, (true, false, false), qc),
        Op2::UnsignedShift => shift_register::<BITS>(a, b, (false, false, false), qc),
        Op2::SignedSaturatingShift => shift_register::<BITS>(a, b, (true, false, true), qc),
        Op2::UnsignedSaturatingShift => shift_register::<BITS>(a, b, (false, false, true), qc),
        Op2::SignedRoundingShift => shift_register::<BITS>(a, b, (true, true, false), qc),
        Op2::UnsignedRoundingShift => shift_register::<BITS>(a, b, (false, true, false), qc),
        Op2::SignedSaturatingRoundingShift => shift_register::<BITS>(a, b, (true, true, true), qc),
        _ => shift_register::<BITS>(a, b, (false, true, true), qc),
    }
}

fn saturating_op<const BITS: u32>(op: Op2, a: u64, b: u64, qc: &mut bool) -> u64 {
    match op {
        Op2::SignedSaturatingAdd => saturate::<BITS>(exact::<BITS>(a, true) + exact::<BITS>(b, true), true, qc),
        Op2::UnsignedSaturatingAdd => {
            saturate::<BITS>(exact::<BITS>(a, false) + exact::<BITS>(b, false), false, qc)
        }
        Op2::SignedSaturatingSub => saturate::<BITS>(exact::<BITS>(a, true) - exact::<BITS>(b, true), true, qc),
        _ => saturate::<BITS>(exact::<BITS>(a, false) - exact::<BITS>(b, false), false, qc),
    }
}

fn halving_op<const BITS: u32>(op: Op2, a: u64, b: u64) -> u64 {
    match op {
        Op2::SignedHalvingAdd => halve::<BITS>(a, b, true, false, false),
        Op2::UnsignedHalvingAdd => halve::<BITS>(a, b, false, false, false),
        Op2::SignedRoundingHalvingAdd => halve::<BITS>(a, b, true, true, false),
        Op2::UnsignedRoundingHalvingAdd => halve::<BITS>(a, b, false, true, false),
        Op2::SignedHalvingSub => halve::<BITS>(a, b, true, false, true),
        _ => halve::<BITS>(a, b, false, false, true),
    }
}

fn compare_op<const BITS: u32>(op: Op2, a: u64, b: u64) -> u64 {
    match op {
        Op2::CompareGreater => mask_if::<BITS>(signed::<BITS>(a) > signed::<BITS>(b)),
        Op2::CompareHigher => mask_if::<BITS>(a > b),
        Op2::CompareGreaterEqual => mask_if::<BITS>(signed::<BITS>(a) >= signed::<BITS>(b)),
        Op2::CompareHigherSame => mask_if::<BITS>(a >= b),
        Op2::CompareEqual => mask_if::<BITS>(a == b),
        _ => mask_if::<BITS>(a & b != 0),
    }
}

fn extremum_op<const BITS: u32>(op: Op2, a: u64, b: u64) -> u64 {
    match op {
        Op2::SignedMax => if signed::<BITS>(a) >= signed::<BITS>(b) { a } else { b },
        Op2::UnsignedMax => a.max(b),
        Op2::SignedMin => if signed::<BITS>(a) <= signed::<BITS>(b) { a } else { b },
        _ => a.min(b),
    }
}

#[must_use]
#[expect(clippy::inline_always)]
#[inline(always)]
pub fn op2<const BITS: u32>(op: Op2, operands: (u64, u64), accumulator: u64, qc: &mut bool) -> u64 {
    let (a, b) = operands;
    let mask = ones(BITS);
    match op {
        Op2::Add => a.wrapping_add(b) & mask,
        Op2::Sub => a.wrapping_sub(b) & mask,
        Op2::Mul => a.wrapping_mul(b) & mask,
        Op2::Mla => accumulator.wrapping_add(a.wrapping_mul(b)) & mask,
        Op2::Mls => accumulator.wrapping_sub(a.wrapping_mul(b)) & mask,
        Op2::Pmul => polynomial_multiply_byte(a, b) & mask,
        Op2::SignedHalvingAdd
        | Op2::UnsignedHalvingAdd
        | Op2::SignedRoundingHalvingAdd
        | Op2::UnsignedRoundingHalvingAdd
        | Op2::SignedHalvingSub
        | Op2::UnsignedHalvingSub => halving_op::<BITS>(op, a, b),
        Op2::SignedSaturatingAdd
        | Op2::UnsignedSaturatingAdd
        | Op2::SignedSaturatingSub
        | Op2::UnsignedSaturatingSub => saturating_op::<BITS>(op, a, b, qc),
        Op2::CompareGreater
        | Op2::CompareHigher
        | Op2::CompareGreaterEqual
        | Op2::CompareHigherSame
        | Op2::CompareEqual
        | Op2::CompareTest => compare_op::<BITS>(op, a, b),
        Op2::SignedShift
        | Op2::UnsignedShift
        | Op2::SignedSaturatingShift
        | Op2::UnsignedSaturatingShift
        | Op2::SignedRoundingShift
        | Op2::UnsignedRoundingShift
        | Op2::SignedSaturatingRoundingShift
        | Op2::UnsignedSaturatingRoundingShift => shift_op::<BITS>(op, a, b, qc),
        Op2::SignedMax | Op2::UnsignedMax | Op2::SignedMin | Op2::UnsignedMin => extremum_op::<BITS>(op, a, b),
        Op2::SignedAbsDiff => abs_diff_low::<BITS>(a, b, true),
        Op2::UnsignedAbsDiff => abs_diff_low::<BITS>(a, b, false),
        Op2::SignedAbsDiffAccumulate => accumulator.wrapping_add(abs_diff_low::<BITS>(a, b, true)) & mask,
        Op2::UnsignedAbsDiffAccumulate => accumulator.wrapping_add(abs_diff_low::<BITS>(a, b, false)) & mask,
        Op2::DoublingMulHigh => doubling_mul_high::<BITS>(a, b, false, qc),
        Op2::RoundingDoublingMulHigh => doubling_mul_high::<BITS>(a, b, true, qc),
    }
}

struct Op2Lane<'a> {
    op: Op2,
    qc: &'a mut bool,
}

impl LaneFn for Op2Lane<'_> {
    #[expect(clippy::inline_always)]
    #[inline(always)]
    fn lane<const BITS: u32>(&mut self, a: u64, b: u64, accumulator: u64) -> u64 {
        op2::<BITS>(self.op, (a, b), accumulator, self.qc)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Product {
    Plain,
    Added,
    Subtracted,
}

struct Multiply(Product);

impl HalfFn for Multiply {
    #[expect(clippy::inline_always)]
    #[inline(always)]
    fn half<const BITS: u32>(&mut self, operands: Halves, count: u32) -> u64 {
        let mask = ones(BITS);
        let Halves { n: mut a, m: mut b, accumulator: mut c } = operands;
        let mut result = 0_u64;
        let mut shift = 0_u32;
        while shift < DOUBLE_WORD_BITS {
            let product = (a & mask).wrapping_mul(b & mask);
            let lane = match self.0 {
                Product::Plain => product,
                Product::Added => (c & mask).wrapping_add(product),
                Product::Subtracted => (c & mask).wrapping_sub(product),
            };
            result |= (lane & mask).wrapping_shl(shift);
            a = a.wrapping_shr(BITS);
            b = b.wrapping_shr(BITS);
            c = c.wrapping_shr(BITS);
            shift = shift.wrapping_add(BITS);
        }
        result & swar::Lane::of(BITS.trailing_zeros().wrapping_sub(BYTE_BITS.trailing_zeros())).keep(count)
    }
}

pub fn map2<const BITS: u32>(op: Op2, operands: (&Quad, &Quad, &Quad), lanes: u32, qc: &mut bool) -> Quad {
    let size = BITS.trailing_zeros().wrapping_sub(BYTE_BITS.trailing_zeros());
    let lane = swar::Lane::of(size);
    let (n, m, _) = operands;
    match op {
        Op2::Add => return swar::add_quad(lane, (n, m), lanes),
        Op2::Sub => return swar::sub_quad(lane, (n, m), lanes),
        Op2::CompareEqual => return swar::compare_equal_quad(lane, (n, m), lanes),
        Op2::Mul | Op2::Mla | Op2::Mls => {
            let product = match op {
                Op2::Mul => Product::Plain,
                Op2::Mla => Product::Added,
                _ => Product::Subtracted,
            };
            return map_quad::<BITS, _>(&mut Multiply(product), operands, lanes);
        }
        _ if swar::handles_same(op) => return swar::same_quad(op, size, operands, lanes),
        _ => {}
    }
    map_quad::<BITS, _>(&mut PerLane(Op2Lane { op, qc }), operands, lanes)
}

#[cfg(test)]
mod tests {
    use super::super::lanes::{BITS_BYTE, BITS_DOUBLE, BITS_HALF, BITS_WORD, ZERO, get, put};
    use super::super::samples::Samples;
    use super::*;

    const SWAR_OPS: [Op2; 20] = [
        Op2::Add,
        Op2::Sub,
        Op2::CompareEqual,
        Op2::CompareTest,
        Op2::CompareGreater,
        Op2::CompareHigher,
        Op2::CompareGreaterEqual,
        Op2::CompareHigherSame,
        Op2::SignedMax,
        Op2::UnsignedMax,
        Op2::SignedMin,
        Op2::UnsignedMin,
        Op2::SignedAbsDiff,
        Op2::UnsignedAbsDiff,
        Op2::SignedAbsDiffAccumulate,
        Op2::UnsignedAbsDiffAccumulate,
        Op2::SignedHalvingAdd,
        Op2::UnsignedHalvingAdd,
        Op2::SignedRoundingHalvingAdd,
        Op2::UnsignedRoundingHalvingAdd,
    ];
    const SAMPLES: u32 = 3000;

    fn reference<const BITS: u32>(op: Op2, operands: (&Quad, &Quad, &Quad), lanes: u32) -> Quad {
        let (n, m, accumulator) = operands;
        let mut result = ZERO;
        let mut qc = false;
        let mut index = 0;
        while index < lanes {
            let value = op2::<BITS>(op, (get::<BITS>(n, index), get::<BITS>(m, index)), get::<BITS>(accumulator, index), &mut qc);
            put::<BITS>(&mut result, index, value);
            index += 1;
        }
        result
    }

    fn check<const BITS: u32>(op: Op2, samples: &mut Samples) {
        for _ in 0..SAMPLES {
            let (n, m, accumulator) = (samples.quad(), samples.quad(), samples.quad());
            let total = 128 / BITS;
            for lanes in [total, total / 2, 1] {
                let mut qc = false;
                let got = map2::<BITS>(op, (&n, &m, &accumulator), lanes, &mut qc);
                assert_eq!(got, reference::<BITS>(op, (&n, &m, &accumulator), lanes), "{op:?} bits {BITS} lanes {lanes} {n:x?} {m:x?}");
            }
        }
    }

    #[test]
    fn word_tricks_match_the_lane_by_lane_operation_for_every_size() {
        let mut samples = Samples::new();
        for op in SWAR_OPS {
            check::<BITS_BYTE>(op, &mut samples);
            check::<BITS_HALF>(op, &mut samples);
            check::<BITS_WORD>(op, &mut samples);
            check::<BITS_DOUBLE>(op, &mut samples);
        }
    }
}
