use kwemu_state::field::low_word;

pub use kwemu_state::arith::{smulh as mul_high_signed, umulh as mul_high_unsigned};

pub const INVALID: u32 = 0x10;
pub const DIVIDE_BY_ZERO: u32 = 0x08;
pub const OVERFLOW: u32 = 0x04;
pub const UNDERFLOW: u32 = 0x02;
pub const INEXACT: u32 = 0x01;

pub const TINY_HALF: u64 = 2;
const LEAD_BIT: u32 = 62;
const WORD_BITS: u32 = 64;
const TOP_BIT: u32 = 63;
const WIDE_BITS: u32 = 128;
const WIDE_TOP_BIT: i32 = 127;
const WIDE_LEAD_BIT: i32 = 124;
const PRODUCT_CARRY_BIT: u32 = 61;
const PRODUCT_CARRY_SHIFT: u32 = 1;
const PRODUCT_PLAIN_SHIFT: u32 = 2;
const ODD_BIT: u64 = 1;
const FAST_EXPONENT_MIN: u64 = 2;
const FMA_OPERAND_SPAN: i32 = 990;
const FMA_ADDEND_SPAN: i32 = 1000;
const FMA_PRODUCT_MIN: i32 = -900;
const FMA_PRODUCT_MAX: i32 = 1000;
const VELTKAMP_SPLITTER: f64 = 134_217_729.0;
const F64_SIGN: u64 = 1 << TOP_BIT;
const F64_ZERO: f64 = 0.0;
const SQRT_NEWTON_STEPS: u32 = 3;
const SQRT_MAGIC: u64 = 0x5fe6_eb50_c7b5_37a9;
const SQRT_HALF: f64 = 0.5;
const SQRT_TWO: f64 = 2.0;
const SQRT_THREE_HALVES: f64 = 1.5;
const SQRT_ROOT_SCALE: f64 = 2_147_483_648.0;
const SQRT_WORD_SCALE: f64 = 18_446_744_073_709_551_616.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rounding {
    TieEven,
    TowardZero,
    Down,
    Up,
    TieAway,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    fraction_bits: u32,
    exponent_bits: u32,
}

pub const HALF: Format = Format::new(10, 5);
pub const SINGLE: Format = Format::new(23, 8);
pub const DOUBLE: Format = Format::new(52, 11);

impl Format {
    #[must_use]
    pub const fn new(fraction_bits: u32, exponent_bits: u32) -> Self {
        Self { fraction_bits, exponent_bits }
    }

    #[must_use]
    pub const fn fraction_bits(self) -> u32 {
        self.fraction_bits
    }

    #[must_use]
    pub const fn exponent_bits(self) -> u32 {
        self.exponent_bits
    }

    #[must_use]
    pub const fn total_bits(self) -> u32 {
        self.fraction_bits.wrapping_add(self.exponent_bits).wrapping_add(1)
    }

    #[must_use]
    pub const fn sign(self) -> u64 {
        1_u64.wrapping_shl(self.total_bits().wrapping_sub(1))
    }

    #[must_use]
    pub const fn fraction_mask(self) -> u64 {
        1_u64.wrapping_shl(self.fraction_bits).wrapping_sub(1)
    }

    #[must_use]
    pub const fn max_exponent_field(self) -> u64 {
        1_u64.wrapping_shl(self.exponent_bits).wrapping_sub(1)
    }

    #[must_use]
    pub const fn width_mask(self) -> u64 {
        self.sign() | self.sign().wrapping_sub(1)
    }

    #[must_use]
    pub const fn infinity(self) -> u64 {
        self.max_exponent_field().wrapping_shl(self.fraction_bits)
    }

    #[must_use]
    pub const fn quiet_bit(self) -> u64 {
        1_u64.wrapping_shl(self.fraction_bits.wrapping_sub(1))
    }

    #[must_use]
    pub const fn default_nan(self) -> u64 {
        self.infinity() | self.quiet_bit()
    }

    #[must_use]
    pub const fn smallest_normal(self) -> u64 {
        1_u64.wrapping_shl(self.fraction_bits)
    }

    #[must_use]
    pub const fn largest_finite(self) -> u64 {
        self.infinity().wrapping_sub(1)
    }

    #[must_use]
    pub const fn bias(self) -> i32 {
        1_i32.wrapping_shl(self.exponent_bits.wrapping_sub(1)).wrapping_sub(1)
    }

    #[must_use]
    pub fn one(self) -> u64 {
        exponent_to_field(self.bias()).wrapping_shl(self.fraction_bits)
    }

    #[must_use]
    pub const fn dropped_bits(self) -> u32 {
        LEAD_BIT.wrapping_sub(self.fraction_bits)
    }

    const fn half_unit(self) -> u64 {
        1_u64.wrapping_shl(self.dropped_bits().wrapping_sub(1))
    }

    #[must_use]
    pub const fn exponent_field(self, x: u64) -> u64 {
        x.wrapping_shr(self.fraction_bits) & self.max_exponent_field()
    }

    #[must_use]
    pub fn signed_exponent_field(self, x: u64) -> i32 {
        exponent_to_signed(self.exponent_field(x))
    }

    #[must_use]
    pub const fn is_nan(self, x: u64) -> bool {
        x & !self.sign() > self.infinity()
    }

    #[must_use]
    pub const fn is_signalling_nan(self, x: u64) -> bool {
        self.is_nan(x) && x & self.quiet_bit() == 0
    }

    #[must_use]
    pub const fn is_quiet_nan(self, x: u64) -> bool {
        self.is_nan(x) && x & self.quiet_bit() != 0
    }

    #[must_use]
    pub const fn is_infinity(self, x: u64) -> bool {
        x & !self.sign() == self.infinity()
    }

    #[must_use]
    pub const fn is_zero(self, x: u64) -> bool {
        x & !self.sign() == 0
    }

    #[must_use]
    pub const fn is_negative(self, x: u64) -> bool {
        x & self.sign() != 0
    }

    #[must_use]
    pub const fn is_denormal(self, x: u64) -> bool {
        self.exponent_field(x) == 0 && x & self.fraction_mask() != 0
    }

    #[must_use]
    pub const fn signed(self, negative: bool, magnitude: u64) -> u64 {
        if negative { self.sign() | magnitude } else { magnitude }
    }

    #[must_use]
    pub const fn magnitude(self, x: u64) -> u64 {
        x & !self.sign()
    }
}

fn exponent_to_field(exponent: i32) -> u64 {
    u64::from(exponent.cast_unsigned())
}

fn exponent_to_signed(field: u64) -> i32 {
    let [first, second, third, fourth, ..] = field.to_le_bytes();
    i32::from_le_bytes([first, second, third, fourth])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unpacked {
    pub negative: bool,
    pub exponent: i32,
    pub significand: u64,
}

#[must_use]
pub fn unpack(format: Format, x: u64) -> Unpacked {
    let field = format.signed_exponent_field(x);
    let fraction = x & format.fraction_mask();
    let negative = format.is_negative(x);
    if field == 0 {
        let lift = fraction.leading_zeros().wrapping_sub(1);
        let exponent = 1_i32
            .wrapping_sub(format.bias())
            .wrapping_sub(format.fraction_bits.cast_signed())
            .wrapping_add(LEAD_BIT.cast_signed())
            .wrapping_sub(lift.cast_signed());
        return Unpacked { negative, exponent, significand: fraction.wrapping_shl(lift) };
    }
    let significand = (fraction | format.smallest_normal()).wrapping_shl(format.dropped_bits());
    Unpacked { negative, exponent: field.wrapping_sub(format.bias()), significand }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wide {
    pub high: u64,
    pub low: u64,
}

#[must_use]
pub fn mul_wide(a: u64, b: u64) -> Wide {
    Wide { high: mul_high_unsigned(a, b), low: a.wrapping_mul(b) }
}

#[must_use]
pub fn shift_right_sticky(x: u64, count: u32) -> u64 {
    if count == 0 {
        x
    } else if count >= WORD_BITS {
        u64::from(x != 0)
    } else {
        x.wrapping_shr(count) | u64::from(x.wrapping_shl(WORD_BITS.wrapping_sub(count)) != 0)
    }
}

fn shift_right_sticky_wide(x: Wide, count: u32) -> Wide {
    if count == 0 {
        return x;
    }
    if count < WORD_BITS {
        let back = WORD_BITS.wrapping_sub(count);
        let lost = u64::from(x.low.wrapping_shl(back) != 0);
        return Wide { high: x.high.wrapping_shr(count), low: x.low.wrapping_shr(count) | x.high.wrapping_shl(back) | lost };
    }
    if count < WIDE_BITS {
        let beyond = count.wrapping_sub(WORD_BITS);
        let low = if beyond == 0 { x.high } else { x.high.wrapping_shr(beyond) };
        let lost_high = beyond != 0 && x.high.wrapping_shl(WORD_BITS.wrapping_sub(beyond)) != 0;
        return Wide { high: 0, low: low | u64::from(x.low != 0 || lost_high) };
    }
    Wide { high: 0, low: u64::from((x.high | x.low) != 0) }
}

fn add_wide(a: Wide, b: Wide) -> Wide {
    let low = a.low.wrapping_add(b.low);
    Wide { high: a.high.wrapping_add(b.high).wrapping_add(u64::from(low < a.low)), low }
}

fn sub_wide(a: Wide, b: Wide) -> Wide {
    Wide { high: a.high.wrapping_sub(b.high).wrapping_sub(u64::from(a.low < b.low)), low: a.low.wrapping_sub(b.low) }
}

fn less_wide(a: Wide, b: Wide) -> bool {
    a.high < b.high || (a.high == b.high && a.low < b.low)
}

fn round_increments(rounding: Rounding, negative: bool, lsb: u64, rem: u64, half: u64) -> bool {
    match rounding {
        Rounding::TieEven => rem > half || (rem == half && lsb & 1 != 0),
        Rounding::TowardZero => false,
        Rounding::Down => negative && rem != 0,
        Rounding::Up => !negative && rem != 0,
        Rounding::TieAway => rem >= half,
    }
}

fn overflow_to_infinity(rounding: Rounding, negative: bool) -> bool {
    match rounding {
        Rounding::TieEven | Rounding::TieAway => true,
        Rounding::Up => !negative,
        Rounding::Down => negative,
        Rounding::TowardZero => false,
    }
}

fn overflow(format: Format, negative: bool, rounding: Rounding, flags: &mut u32) -> u64 {
    *flags |= OVERFLOW | INEXACT;
    let magnitude =
        if overflow_to_infinity(rounding, negative) { format.infinity() } else { format.largest_finite() };
    format.signed(negative, magnitude)
}

fn exact_zero_sign(format: Format, rounding: Rounding) -> u64 {
    if matches!(rounding, Rounding::Down) { format.sign() } else { 0 }
}

#[must_use]
pub fn round_pack(format: Format, negative: bool, exponent: i32, significand: u64, rounding: Rounding, flags: &mut u32) -> u64 {
    let dropped = format.dropped_bits();
    let remainder_mask = 1_u64.wrapping_shl(dropped).wrapping_sub(1);
    let half = format.half_unit();
    let biased = exponent.wrapping_add(format.bias());
    if biased >= 1 {
        let mut kept = significand.wrapping_shr(dropped);
        let remainder = significand & remainder_mask;
        if round_increments(rounding, negative, kept, remainder, half) {
            kept = kept.wrapping_add(1);
        }
        let mut field = biased;
        if kept.wrapping_shr(format.fraction_bits.wrapping_add(1)) != 0 {
            kept = kept.wrapping_shr(1);
            field = field.wrapping_add(1);
        }
        if exponent_to_field(field) >= format.max_exponent_field() {
            return overflow(format, negative, rounding, flags);
        }
        if remainder != 0 {
            *flags |= INEXACT;
        }
        let packed = exponent_to_field(field).wrapping_shl(format.fraction_bits) | (kept & format.fraction_mask());
        return format.signed(negative, packed);
    }
    let mut tiny = true;
    if biased == 0 {
        let kept = significand.wrapping_shr(dropped);
        let increment = u64::from(round_increments(rounding, negative, kept, significand & remainder_mask, half));
        if kept.wrapping_add(increment).wrapping_shr(format.fraction_bits.wrapping_add(1)) != 0 {
            tiny = false;
        }
    }
    let shifted = shift_right_sticky(significand, 1_i32.wrapping_sub(biased).cast_unsigned());
    let mut kept = shifted.wrapping_shr(dropped);
    let remainder = shifted & remainder_mask;
    if round_increments(rounding, negative, kept, remainder, half) {
        kept = kept.wrapping_add(1);
    }
    if remainder != 0 {
        *flags |= INEXACT;
        if tiny {
            *flags |= UNDERFLOW;
        }
    }
    format.signed(negative, kept)
}

fn is_nan_pair(format: Format, a: u64, b: u64, flags: &mut u32) -> bool {
    if !format.is_nan(a) && !format.is_nan(b) {
        return false;
    }
    if format.is_signalling_nan(a) || format.is_signalling_nan(b) {
        *flags |= INVALID;
    }
    true
}

fn odd_significand(format: Format, x: u64) -> u64 {
    let mut significand = x & format.fraction_mask();
    if format.exponent_field(x) != 0 {
        significand |= format.smallest_normal();
    }
    significand.wrapping_shr(significand.trailing_zeros())
}

fn bit_length(value: u64) -> u32 {
    WORD_BITS.wrapping_sub(value.leading_zeros())
}

fn is_fast_result(format: Format, bits: u64) -> bool {
    let field = format.exponent_field(bits);
    field >= FAST_EXPONENT_MIN && field < format.max_exponent_field().wrapping_sub(1)
}

fn nonzero(value: f64) -> bool {
    value.to_bits() & !F64_SIGN != 0
}

fn same_value(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits()
}

fn positive(value: f64) -> bool {
    value > F64_ZERO
}

fn widen(format: Format, bits: u64) -> f64 {
    if format == SINGLE { f64::from(f32::from_bits(low_word(bits))) } else { f64::from_bits(bits) }
}

#[expect(clippy::cast_possible_truncation)]
fn demote(value: f64) -> f32 {
    value as f32
}

#[derive(Clone, Copy, Debug)]
struct Sum {
    value: f64,
    error: f64,
}

fn two_sum(x: f64, y: f64) -> Sum {
    let value = x + y;
    let virtual_y = value - x;
    let virtual_x = value - virtual_y;
    Sum { value, error: (x - virtual_x) + (y - virtual_y) }
}

fn rounded_to_single(value: f64) -> (u64, f64) {
    let narrow = demote(value);
    (u64::from(narrow.to_bits()), f64::from(narrow))
}

fn add_fast(format: Format, a: u64, b: u64, flags: &mut u32) -> Option<u64> {
    if format != SINGLE && format != DOUBLE {
        return None;
    }
    let sum = two_sum(widen(format, a), widen(format, b));
    let (bits, inexact) = if format == DOUBLE {
        (sum.value.to_bits(), nonzero(sum.error))
    } else {
        let (bits, back) = rounded_to_single(sum.value);
        (bits, nonzero(sum.error) || !same_value(back, sum.value))
    };
    if !is_fast_result(format, bits) {
        return None;
    }
    if inexact {
        *flags |= INEXACT;
    }
    Some(bits)
}

#[must_use]
#[expect(clippy::inline_always)]
#[inline(always)]
pub fn add(format: Format, a: u64, b: u64, rounding: Rounding, flags: &mut u32) -> u64 {
    if rounding == Rounding::TieEven
        && let Some(result) = add_fast(format, a, b, flags)
    {
        return result;
    }
    add_slow(format, a, b, rounding, flags)
}

fn add_slow(format: Format, a: u64, b: u64, rounding: Rounding, flags: &mut u32) -> u64 {
    if is_nan_pair(format, a, b, flags) {
        return format.default_nan();
    }
    if format.is_infinity(a) {
        if format.is_infinity(b) && format.is_negative(a) != format.is_negative(b) {
            *flags |= INVALID;
            return format.default_nan();
        }
        return a;
    }
    if format.is_infinity(b) {
        return b;
    }
    if format.is_zero(a) {
        if format.is_zero(b) {
            return if format.is_negative(a) == format.is_negative(b) { a } else { exact_zero_sign(format, rounding) };
        }
        return b;
    }
    if format.is_zero(b) {
        return a;
    }
    add_finite(format, unpack(format, a), unpack(format, b), rounding, flags)
}

fn add_finite(format: Format, first: Unpacked, second: Unpacked, rounding: Rounding, flags: &mut u32) -> u64 {
    let (larger, smaller) = if second.exponent > first.exponent
        || (second.exponent == first.exponent && second.significand > first.significand)
    {
        (second, first)
    } else {
        (first, second)
    };
    let aligned = shift_right_sticky(smaller.significand, larger.exponent.wrapping_sub(smaller.exponent).cast_unsigned());
    if larger.negative == smaller.negative {
        let mut significand = larger.significand.wrapping_add(aligned);
        let mut exponent = larger.exponent;
        if significand.wrapping_shr(TOP_BIT) != 0 {
            significand = significand.wrapping_shr(1) | (significand & 1);
            exponent = exponent.wrapping_add(1);
        }
        return round_pack(format, larger.negative, exponent, significand, rounding, flags);
    }
    let difference = larger.significand.wrapping_sub(aligned);
    if difference == 0 {
        return exact_zero_sign(format, rounding);
    }
    let lift = difference.leading_zeros().wrapping_sub(1);
    let exponent = larger.exponent.wrapping_sub(lift.cast_signed());
    round_pack(format, larger.negative, exponent, difference.wrapping_shl(lift), rounding, flags)
}

#[must_use]
#[expect(clippy::inline_always)]
#[inline(always)]
pub fn sub(format: Format, a: u64, b: u64, rounding: Rounding, flags: &mut u32) -> u64 {
    add(format, a, b ^ format.sign(), rounding, flags)
}

fn mul_fast(format: Format, a: u64, b: u64, flags: &mut u32) -> Option<u64> {
    if format == DOUBLE {
        mul_double_fast(a, b, flags)
    } else if format == SINGLE {
        mul_single_fast(a, b, flags)
    } else {
        None
    }
}

fn mul_double_fast(a: u64, b: u64, flags: &mut u32) -> Option<u64> {
    let bits = (f64::from_bits(a) * f64::from_bits(b)).to_bits();
    if !is_fast_result(DOUBLE, bits) {
        return None;
    }
    if !product_is_exact(DOUBLE, a, b) {
        *flags |= INEXACT;
    }
    Some(bits)
}

fn mul_single_fast(a: u64, b: u64, flags: &mut u32) -> Option<u64> {
    let product = widen(SINGLE, a) * widen(SINGLE, b);
    let (bits, back) = rounded_to_single(product);
    if !is_fast_result(SINGLE, bits) {
        return None;
    }
    if !same_value(back, product) {
        *flags |= INEXACT;
    }
    Some(bits)
}

fn product_is_exact(format: Format, a: u64, b: u64) -> bool {
    let odd_a = odd_significand(format, a);
    let odd_b = odd_significand(format, b);
    let length = bit_length(odd_a).wrapping_add(bit_length(odd_b));
    let capacity = format.fraction_bits.wrapping_add(1);
    length <= capacity
        || (length == capacity.wrapping_add(1) && odd_a.wrapping_mul(odd_b) < 1_u64.wrapping_shl(capacity))
}

#[must_use]
#[expect(clippy::inline_always)]
#[inline(always)]
pub fn mul(format: Format, a: u64, b: u64, rounding: Rounding, flags: &mut u32) -> u64 {
    if rounding == Rounding::TieEven
        && let Some(result) = mul_fast(format, a, b, flags)
    {
        return result;
    }
    mul_slow(format, a, b, rounding, flags)
}

fn mul_slow(format: Format, a: u64, b: u64, rounding: Rounding, flags: &mut u32) -> u64 {
    if is_nan_pair(format, a, b, flags) {
        return format.default_nan();
    }
    let negative = format.is_negative(a) != format.is_negative(b);
    if format.is_infinity(a) || format.is_infinity(b) {
        if format.is_zero(a) || format.is_zero(b) {
            *flags |= INVALID;
            return format.default_nan();
        }
        return format.signed(negative, format.infinity());
    }
    if format.is_zero(a) || format.is_zero(b) {
        return format.signed(negative, 0);
    }
    mul_core(format, negative, unpack(format, a), unpack(format, b), rounding, flags)
}

fn mul_core(format: Format, negative: bool, a: Unpacked, b: Unpacked, rounding: Rounding, flags: &mut u32) -> u64 {
    let product = mul_wide(a.significand, b.significand);
    let mut exponent = a.exponent.wrapping_add(b.exponent);
    let significand = if product.high.wrapping_shr(PRODUCT_CARRY_BIT) != 0 {
        exponent = exponent.wrapping_add(1);
        product.high.wrapping_shl(PRODUCT_CARRY_SHIFT)
            | product.low.wrapping_shr(WORD_BITS.wrapping_sub(PRODUCT_CARRY_SHIFT))
            | u64::from(product.low.wrapping_shl(PRODUCT_CARRY_SHIFT) != 0)
    } else {
        product.high.wrapping_shl(PRODUCT_PLAIN_SHIFT)
            | product.low.wrapping_shr(WORD_BITS.wrapping_sub(PRODUCT_PLAIN_SHIFT))
            | u64::from(product.low.wrapping_shl(PRODUCT_PLAIN_SHIFT) != 0)
    };
    round_pack(format, negative, exponent, significand, rounding, flags)
}

fn div_fast(format: Format, a: u64, b: u64, flags: &mut u32) -> Option<u64> {
    if format == DOUBLE {
        div_double_fast(a, b, flags)
    } else if format == SINGLE {
        div_single_fast(a, b, flags)
    } else {
        None
    }
}

fn div_double_fast(a: u64, b: u64, flags: &mut u32) -> Option<u64> {
    let bits = (f64::from_bits(a) / f64::from_bits(b)).to_bits();
    if !is_fast_result(DOUBLE, bits) {
        return None;
    }
    if odd_significand(DOUBLE, a).wrapping_rem(odd_significand(DOUBLE, b)) != 0 {
        *flags |= INEXACT;
    }
    Some(bits)
}

fn div_single_fast(a: u64, b: u64, flags: &mut u32) -> Option<u64> {
    let (dividend, divisor) = (widen(SINGLE, a), widen(SINGLE, b));
    let (bits, back) = rounded_to_single(dividend / divisor);
    if !is_fast_result(SINGLE, bits) {
        return None;
    }
    if !same_value(back * divisor, dividend) {
        *flags |= INEXACT;
    }
    Some(bits)
}

#[must_use]
#[expect(clippy::inline_always)]
#[inline(always)]
pub fn div(format: Format, a: u64, b: u64, rounding: Rounding, flags: &mut u32) -> u64 {
    if rounding == Rounding::TieEven
        && let Some(result) = div_fast(format, a, b, flags)
    {
        return result;
    }
    div_slow(format, a, b, rounding, flags)
}

fn div_slow(format: Format, a: u64, b: u64, rounding: Rounding, flags: &mut u32) -> u64 {
    if is_nan_pair(format, a, b, flags) {
        return format.default_nan();
    }
    let negative = format.is_negative(a) != format.is_negative(b);
    if format.is_infinity(a) {
        if format.is_infinity(b) {
            *flags |= INVALID;
            return format.default_nan();
        }
        return format.signed(negative, format.infinity());
    }
    if format.is_infinity(b) {
        return format.signed(negative, 0);
    }
    if format.is_zero(b) {
        if format.is_zero(a) {
            *flags |= INVALID;
            return format.default_nan();
        }
        *flags |= DIVIDE_BY_ZERO;
        return format.signed(negative, format.infinity());
    }
    if format.is_zero(a) {
        return format.signed(negative, 0);
    }
    div_finite(format, negative, unpack(format, a), unpack(format, b), rounding, flags)
}

fn div_finite(format: Format, negative: bool, a: Unpacked, b: Unpacked, rounding: Rounding, flags: &mut u32) -> u64 {
    let mut exponent = a.exponent.wrapping_sub(b.exponent);
    let mut dividend = a.significand;
    let divisor = b.significand;
    if dividend < divisor {
        dividend = dividend.wrapping_shl(1);
        exponent = exponent.wrapping_sub(1);
    }
    let mut quotient = 1_u64;
    let mut remainder = dividend.wrapping_sub(divisor);
    let mut step = 0;
    while step < LEAD_BIT {
        remainder = remainder.wrapping_shl(1);
        quotient = quotient.wrapping_shl(1);
        if remainder >= divisor {
            remainder = remainder.wrapping_sub(divisor);
            quotient |= ODD_BIT;
        }
        step = step.wrapping_add(1);
    }
    round_pack(format, negative, exponent, quotient | u64::from(remainder != 0), rounding, flags)
}

#[expect(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn root_estimate(significand: u64) -> u64 {
    let value = significand as f64;
    let half_value = value * SQRT_HALF;
    let mut inverse = f64::from_bits(SQRT_MAGIC.wrapping_sub(value.to_bits().wrapping_shr(1)));
    let mut step = 0;
    while step < SQRT_NEWTON_STEPS {
        inverse *= SQRT_THREE_HALVES - half_value * inverse * inverse;
        step += 1;
    }
    (value * inverse * SQRT_ROOT_SCALE) as u64
}

#[expect(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn root_correction(gap: Wide, estimate: u64) -> u64 {
    let magnitude = gap.high as f64 * SQRT_WORD_SCALE + gap.low as f64;
    (magnitude / (SQRT_TWO * estimate as f64)) as u64
}

fn exact_root(radicand: Wide, estimate: u64) -> (u64, bool) {
    let mut root = estimate;
    let mut square = mul_wide(root, root);
    while less_wide(radicand, square) {
        square = sub_wide(square, Wide { high: 0, low: root.wrapping_shl(1).wrapping_sub(1) });
        root = root.wrapping_sub(1);
    }
    let mut remainder = sub_wide(radicand, square);
    loop {
        let next = Wide { high: 0, low: root.wrapping_shl(1).wrapping_add(1) };
        if less_wide(remainder, next) {
            return (root, remainder.high != 0 || remainder.low != 0);
        }
        remainder = sub_wide(remainder, next);
        root = root.wrapping_add(1);
    }
}

fn sqrt_root(significand: u64) -> (u64, bool) {
    let radicand = Wide { high: significand.wrapping_shr(PRODUCT_PLAIN_SHIFT), low: significand.wrapping_shl(LEAD_BIT) };
    let estimate = root_estimate(significand);
    let square = mul_wide(estimate, estimate);
    let corrected = if less_wide(radicand, square) {
        estimate.wrapping_sub(root_correction(sub_wide(square, radicand), estimate))
    } else {
        estimate.wrapping_add(root_correction(sub_wide(radicand, square), estimate))
    };
    exact_root(radicand, corrected)
}

#[must_use]
pub fn sqrt(format: Format, a: u64, rounding: Rounding, flags: &mut u32) -> u64 {
    if format.is_nan(a) {
        if format.is_signalling_nan(a) {
            *flags |= INVALID;
        }
        return format.default_nan();
    }
    if format.is_zero(a) {
        return a;
    }
    if format.is_negative(a) {
        *flags |= INVALID;
        return format.default_nan();
    }
    if format.is_infinity(a) {
        return a;
    }
    let operand = unpack(format, a);
    let odd = operand.exponent & 1 != 0;
    let significand = if odd { operand.significand.wrapping_shl(1) } else { operand.significand };
    let exponent = if odd { operand.exponent.wrapping_sub(1) } else { operand.exponent };
    let (root, inexact) = sqrt_root(significand);
    round_pack(format, false, exponent.wrapping_shr(1), root | u64::from(inexact), rounding, flags)
}

fn is_infinity_times_zero(format: Format, a: u64, b: u64) -> bool {
    (format.is_infinity(a) && format.is_zero(b)) || (format.is_zero(a) && format.is_infinity(b))
}

#[must_use]
#[expect(clippy::inline_always)]
#[inline(always)]
pub fn fma(format: Format, a: u64, b: u64, addend: u64, rounding: Rounding, flags: &mut u32) -> u64 {
    let infinity_times_zero = is_infinity_times_zero(format, a, b);
    if format.is_nan(a) || format.is_nan(b) || format.is_nan(addend) {
        if format.is_signalling_nan(a)
            || format.is_signalling_nan(b)
            || format.is_signalling_nan(addend)
            || infinity_times_zero
        {
            *flags |= INVALID;
        }
        return format.default_nan();
    }
    if infinity_times_zero {
        *flags |= INVALID;
        return format.default_nan();
    }
    let product_negative = format.is_negative(a) != format.is_negative(b);
    if format.is_infinity(a) || format.is_infinity(b) {
        if format.is_infinity(addend) && format.is_negative(addend) != product_negative {
            *flags |= INVALID;
            return format.default_nan();
        }
        return format.signed(product_negative, format.infinity());
    }
    if format.is_infinity(addend) {
        return addend;
    }
    if format.is_zero(a) || format.is_zero(b) {
        if format.is_zero(addend) {
            return if format.is_negative(addend) == product_negative { addend } else { exact_zero_sign(format, rounding) };
        }
        return addend;
    }
    if rounding == Rounding::TieEven
        && let Some(result) = fma_fast(format, a, b, addend, flags)
    {
        return result;
    }
    fma_slow(format, a, b, addend, rounding, flags)
}

fn fma_fast(format: Format, a: u64, b: u64, addend: u64, flags: &mut u32) -> Option<u64> {
    if format == SINGLE {
        fma_single_fast(a, b, addend, flags)
    } else if format == DOUBLE {
        fma_double_fast(a, b, addend, flags)
    } else {
        None
    }
}

fn fma_slow(format: Format, a: u64, b: u64, addend: u64, rounding: Rounding, flags: &mut u32) -> u64 {
    let product_negative = format.is_negative(a) != format.is_negative(b);
    let first = unpack(format, a);
    let second = unpack(format, b);
    if format.is_zero(addend) {
        return mul_core(format, product_negative, first, second, rounding, flags);
    }
    let third = unpack(format, addend);
    let mut product = mul_wide(first.significand, second.significand);
    let mut addend_wide = Wide { high: third.significand.wrapping_shr(PRODUCT_PLAIN_SHIFT), low: third.significand.wrapping_shl(LEAD_BIT) };
    let product_exponent = first.exponent.wrapping_add(second.exponent);
    let exponent = if product_exponent >= third.exponent {
        addend_wide = shift_right_sticky_wide(addend_wide, product_exponent.wrapping_sub(third.exponent).cast_unsigned());
        product_exponent
    } else {
        product = shift_right_sticky_wide(product, third.exponent.wrapping_sub(product_exponent).cast_unsigned());
        third.exponent
    };
    let (negative, sum) = if product_negative == third.negative {
        (product_negative, add_wide(product, addend_wide))
    } else if less_wide(product, addend_wide) {
        (third.negative, sub_wide(addend_wide, product))
    } else {
        (product_negative, sub_wide(product, addend_wide))
    };
    if sum.high == 0 && sum.low == 0 {
        return exact_zero_sign(format, rounding);
    }
    let lead = if sum.high != 0 {
        WIDE_TOP_BIT.wrapping_sub(sum.high.leading_zeros().cast_signed())
    } else {
        TOP_BIT.cast_signed().wrapping_sub(sum.low.leading_zeros().cast_signed())
    };
    let significand = if lead >= LEAD_BIT.cast_signed() {
        shift_right_sticky_wide(sum, lead.wrapping_sub(LEAD_BIT.cast_signed()).cast_unsigned()).low
    } else {
        sum.low.wrapping_shl(LEAD_BIT.cast_signed().wrapping_sub(lead).cast_unsigned())
    };
    let result_exponent = exponent.wrapping_add(lead).wrapping_sub(WIDE_LEAD_BIT);
    round_pack(format, negative, result_exponent, significand, rounding, flags)
}

fn exponent_field_in(bits: u64, fraction_bits: u32, max_field: u64) -> u64 {
    bits.wrapping_shr(fraction_bits) & max_field
}

fn fma_double_fast(a: u64, b: u64, c: u64, flags: &mut u32) -> Option<u64> {
    let max_field = DOUBLE.max_exponent_field();
    let bias = DOUBLE.bias();
    let field_a = DOUBLE.signed_exponent_field(a);
    let field_b = DOUBLE.signed_exponent_field(b);
    let field_c = DOUBLE.signed_exponent_field(c);
    if field_a == 0 || field_b == 0 || field_c == 0 {
        return None;
    }
    if field_a > bias.wrapping_add(FMA_OPERAND_SPAN)
        || field_b > bias.wrapping_add(FMA_OPERAND_SPAN)
        || field_c > bias.wrapping_add(FMA_ADDEND_SPAN)
    {
        return None;
    }
    if field_a < bias.wrapping_sub(FMA_OPERAND_SPAN) || field_b < bias.wrapping_sub(FMA_OPERAND_SPAN) {
        return None;
    }
    let product_exponent = field_a.wrapping_sub(bias).wrapping_add(field_b.wrapping_sub(bias));
    if !(FMA_PRODUCT_MIN..=FMA_PRODUCT_MAX).contains(&product_exponent) {
        return None;
    }
    let product = two_product(f64::from_bits(a), f64::from_bits(b));
    let head = two_sum(f64::from_bits(c), product.value);
    let mut rounded = two_sum(head.error, product.error);
    let inexact_middle = nonzero(rounded.error);
    if inexact_middle {
        let mut raw = rounded.value.to_bits();
        let field = exponent_field_in(raw, DOUBLE.fraction_bits(), max_field);
        if field == 0 || field == max_field {
            return None;
        }
        if raw & ODD_BIT == 0 {
            let away = positive(rounded.error) == positive(rounded.value);
            raw = if away { raw.wrapping_add(1) } else { raw.wrapping_sub(1) };
            rounded.value = f64::from_bits(raw);
        }
    }
    let result = two_sum(head.value, rounded.value);
    let result_bits = result.value.to_bits();
    if !is_fast_result(DOUBLE, result_bits) {
        return None;
    }
    if inexact_middle || nonzero(result.error) {
        *flags |= INEXACT;
    }
    Some(result_bits)
}

#[derive(Clone, Copy, Debug)]
struct Product {
    value: f64,
    error: f64,
}

fn veltkamp_split(x: f64) -> (f64, f64) {
    let scaled = VELTKAMP_SPLITTER * x;
    let high = scaled - (scaled - x);
    (high, x - high)
}

fn two_product(x: f64, y: f64) -> Product {
    let value = x * y;
    let (x_high, x_low) = veltkamp_split(x);
    let (y_high, y_low) = veltkamp_split(y);
    let error = ((x_high * y_high - value) + x_high * y_low + x_low * y_high) + x_low * y_low;
    Product { value, error }
}

fn fma_single_fast(a: u64, b: u64, c: u64, flags: &mut u32) -> Option<u64> {
    let product = widen(SINGLE, a) * widen(SINGLE, b);
    let addend = widen(SINGLE, c);
    let mut sum = two_sum(product, addend);
    let inexact_sum = nonzero(sum.error);
    if inexact_sum {
        let mut bits = sum.value.to_bits();
        if bits & ODD_BIT == 0 {
            let away = positive(sum.error) == positive(sum.value);
            bits = if away { bits.wrapping_add(1) } else { bits.wrapping_sub(1) };
            sum.value = f64::from_bits(bits);
        }
    }
    let (result_bits, back) = rounded_to_single(sum.value);
    if !is_fast_result(SINGLE, result_bits) {
        return None;
    }
    if inexact_sum || !same_value(back, sum.value) {
        *flags |= INEXACT;
    }
    Some(result_bits)
}

fn from_integer(format: Format, negative: bool, magnitude: u64, rounding: Rounding, flags: &mut u32) -> u64 {
    if magnitude == 0 {
        return 0;
    }
    let lead_zeros = magnitude.leading_zeros();
    if lead_zeros == 0 {
        return round_pack(format, negative, TOP_BIT.cast_signed(), shift_right_sticky(magnitude, 1), rounding, flags);
    }
    let exponent = TOP_BIT.cast_signed().wrapping_sub(lead_zeros.cast_signed());
    round_pack(format, negative, exponent, magnitude.wrapping_shl(lead_zeros.wrapping_sub(1)), rounding, flags)
}

#[must_use]
pub fn round_to_integral(format: Format, a: u64, rounding: Rounding, signal_inexact: bool, flags: &mut u32) -> u64 {
    if format.is_nan(a) {
        if format.is_signalling_nan(a) {
            *flags |= INVALID;
        }
        return format.default_nan();
    }
    let field = format.signed_exponent_field(a);
    let integral_from = format.bias().wrapping_add(format.fraction_bits.cast_signed());
    if field >= integral_from || format.is_zero(a) {
        return a;
    }
    let negative = format.is_negative(a);
    let fraction = a & format.fraction_mask();
    let significand = if field == 0 { fraction } else { fraction | format.smallest_normal() };
    let exponent = if field == 0 { 1_i32.wrapping_sub(format.bias()) } else { field.wrapping_sub(format.bias()) };
    let shift = format.fraction_bits.cast_signed().wrapping_sub(exponent).cast_unsigned();
    let (whole, remainder, half) = if shift < WORD_BITS {
        (
            significand.wrapping_shr(shift),
            significand & 1_u64.wrapping_shl(shift).wrapping_sub(1),
            1_u64.wrapping_shl(shift.wrapping_sub(1)),
        )
    } else {
        (0, 1, TINY_HALF)
    };
    let magnitude = whole.wrapping_add(u64::from(round_increments(rounding, negative, whole, remainder, half)));
    if signal_inexact && remainder != 0 {
        *flags |= INEXACT;
    }
    if magnitude == 0 {
        return format.signed(negative, 0);
    }
    let mut discarded = 0;
    from_integer(format, negative, magnitude, Rounding::TieEven, &mut discarded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    const SAMPLES: [u64; 9] = [0, 1, 2, u64::MAX, 1 << 63, (1 << 63) - 1, 0xdead_beef_cafe_f00d, 0x1234_5678_9abc_def0, 0xffff];

    #[test]
    fn high_products_match_the_wide_arithmetic() {
        for a in SAMPLES {
            for b in SAMPLES {
                assert_eq!(mul_high_unsigned(a, b), ((u128::from(a) * u128::from(b)) >> 64) as u64);
                let signed = (i128::from(a.cast_signed()) * i128::from(b.cast_signed())) >> 64;
                assert_eq!(mul_high_signed(a, b), (signed as i64).cast_unsigned());
            }
        }
    }

    const ROUNDS: [Rounding; 5] =
        [Rounding::TieEven, Rounding::TowardZero, Rounding::Down, Rounding::Up, Rounding::TieAway];
    const CASES: u32 = 40_000;
    const SEED: u64 = 0x9e37_79b9_7f4a_7c15;

    struct Random(u64);

    impl Random {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn operand(&mut self, format: Format) -> u64 {
            let raw = self.next();
            let exponent_choice = self.next() % 8;
            let fraction = if raw & 1 == 0 { raw & format.fraction_mask() } else { raw & 0xf & format.fraction_mask() };
            let max = format.max_exponent_field();
            let bias = u64::try_from(format.bias()).unwrap();
            let field = match exponent_choice {
                0 => 0,
                1 => max,
                2 => max - 1 - (raw >> 8) % 2,
                3 => (raw >> 8) % 3,
                4 => bias + (raw >> 8) % 60 - 30,
                _ => (raw >> 8) % (max + 1),
            };
            let sign = if raw >> 60 & 1 == 0 { 0 } else { format.sign() };
            sign | (field << format.fraction_bits()) | fraction
        }
    }

    fn host32(bits: u64) -> f32 {
        f32::from_bits(u32::try_from(bits).unwrap())
    }

    fn same_or_nan(format: Format, got: u64, want: u64) -> bool {
        (format.is_nan(got) && format.is_nan(want)) || got == want
    }

    fn check_double_against_host(first: u64, second: u64, third: u64) {
        let (left, right, addend) = (f64::from_bits(first), f64::from_bits(second), f64::from_bits(third));
        let mut flags = 0;
        let nearest = Rounding::TieEven;
        let cases = [
            ("add", add(DOUBLE, first, second, nearest, &mut flags), left + right),
            ("mul", mul(DOUBLE, first, second, nearest, &mut flags), left * right),
            ("div", div(DOUBLE, first, second, nearest, &mut flags), left / right),
            ("sqrt", sqrt(DOUBLE, first, nearest, &mut flags), left.sqrt()),
            ("fma", fma(DOUBLE, first, second, third, nearest, &mut flags), left.mul_add(right, addend)),
        ];
        for (name, got, want) in cases {
            assert!(same_or_nan(DOUBLE, got, want.to_bits()), "{name} {first:x} {second:x} {third:x}");
        }
    }

    fn check_single_against_host(first: u64, second: u64, third: u64) {
        let (left, right, addend) = (host32(first), host32(second), host32(third));
        let mut flags = 0;
        let nearest = Rounding::TieEven;
        let cases = [
            ("add", add(SINGLE, first, second, nearest, &mut flags), left + right),
            ("mul", mul(SINGLE, first, second, nearest, &mut flags), left * right),
            ("div", div(SINGLE, first, second, nearest, &mut flags), left / right),
            ("sqrt", sqrt(SINGLE, first, nearest, &mut flags), left.sqrt()),
            ("fma", fma(SINGLE, first, second, third, nearest, &mut flags), left.mul_add(right, addend)),
        ];
        for (name, got, want) in cases {
            assert!(same_or_nan(SINGLE, got, u64::from(want.to_bits())), "{name}32 {first:x} {second:x} {third:x}");
        }
    }

    #[test]
    fn nearest_even_results_match_the_host_for_single_and_double() {
        let mut random = Random(SEED);
        for _ in 0..CASES {
            check_double_against_host(random.operand(DOUBLE), random.operand(DOUBLE), random.operand(DOUBLE));
            check_single_against_host(random.operand(SINGLE), random.operand(SINGLE), random.operand(SINGLE));
        }
    }

    #[test]
    fn fast_paths_agree_with_the_integer_paths_in_value_and_flags() {
        let mut random = Random(SEED ^ 1);
        for format in [SINGLE, DOUBLE] {
            for _ in 0..CASES {
                let (a, b, c) = (random.operand(format), random.operand(format), random.operand(format));
                let (mut fast, mut slow) = (0, 0);
                let r = Rounding::TieEven;
                assert_eq!(add(format, a, b, r, &mut fast), add_slow(format, a, b, r, &mut slow), "add {a:x} {b:x}");
                assert_eq!(mul(format, a, b, r, &mut fast), mul_slow(format, a, b, r, &mut slow), "mul {a:x} {b:x}");
                assert_eq!(div(format, a, b, r, &mut fast), div_slow(format, a, b, r, &mut slow), "div {a:x} {b:x}");
                assert_eq!(fast, slow, "{a:x} {b:x}");
                let (mut fast, mut slow) = (0, 0);
                let finite = ![a, b, c].iter().any(|v| format.is_nan(*v) || format.is_infinity(*v) || format.is_zero(*v));
                if finite {
                    assert_eq!(fma(format, a, b, c, r, &mut fast), fma_slow(format, a, b, c, r, &mut slow), "fma {a:x} {b:x} {c:x}");
                    assert_eq!(fast, slow, "fma {a:x} {b:x} {c:x}");
                }
            }
        }
    }

    #[test]
    fn directed_roundings_bracket_the_nearest_result() {
        let mut random = Random(SEED ^ 2);
        for _ in 0..CASES {
            let (a, b) = (random.operand(DOUBLE), random.operand(DOUBLE));
            for operation in 0..3 {
                let run = |rounding: Rounding, flags: &mut u32| match operation {
                    0 => add(DOUBLE, a, b, rounding, flags),
                    1 => mul(DOUBLE, a, b, rounding, flags),
                    _ => div(DOUBLE, a, b, rounding, flags),
                };
                let mut flags = [0_u32; 5];
                let results: Vec<u64> = ROUNDS.iter().enumerate().map(|(index, r)| run(*r, &mut flags[index])).collect();
                if DOUBLE.is_nan(results[0]) {
                    continue;
                }
                let exact = flags[0] & INEXACT == 0;
                for mask in flags {
                    assert_eq!(mask & INEXACT == 0, exact, "{a:x} {b:x} {operation}");
                }
                let (nearest, down, up) = (f64::from_bits(results[0]), f64::from_bits(results[2]), f64::from_bits(results[3]));
                assert!(down <= nearest && nearest <= up, "{a:x} {b:x} {operation}");
                if exact && !DOUBLE.is_zero(results[0]) {
                    assert!(results[1] == results[0] && results[2] == results[3], "{a:x} {b:x} {operation}");
                }
            }
        }
    }

    #[test]
    fn exact_edge_cases_raise_the_expected_flags() {
        let one = DOUBLE.one();
        let mut flags = 0;
        assert_eq!(div(DOUBLE, one, 0, Rounding::TieEven, &mut flags), DOUBLE.infinity());
        assert_eq!(flags, DIVIDE_BY_ZERO);
        flags = 0;
        assert_eq!(div(DOUBLE, 0, 0, Rounding::TieEven, &mut flags), DOUBLE.default_nan());
        assert_eq!(flags, INVALID);
        flags = 0;
        let huge = 1e300_f64.to_bits();
        assert_eq!(mul(DOUBLE, huge, huge, Rounding::TieEven, &mut flags), DOUBLE.infinity());
        assert_eq!(flags, OVERFLOW | INEXACT);
        assert_eq!(mul(DOUBLE, huge, huge, Rounding::TowardZero, &mut flags), DOUBLE.largest_finite());
        flags = 0;
        let tiny = 1e-300_f64.to_bits();
        let _ = mul(DOUBLE, tiny, tiny, Rounding::TieEven, &mut flags);
        assert_eq!(flags, UNDERFLOW | INEXACT);
        flags = 0;
        assert_eq!(sqrt(DOUBLE, 2.0_f64.to_bits(), Rounding::Down, &mut flags), 2.0_f64.sqrt().to_bits() - 1);
        assert_eq!(flags, INEXACT);
        flags = 0;
        assert_eq!(sqrt(DOUBLE, 4.0_f64.to_bits(), Rounding::Up, &mut flags), 2.0_f64.to_bits());
        assert_eq!(flags, 0);
        assert_eq!(round_to_integral(DOUBLE, 2.5_f64.to_bits(), Rounding::TieAway, false, &mut flags), 3.0_f64.to_bits());
        assert_eq!(round_to_integral(DOUBLE, (-0.4_f64).to_bits(), Rounding::TieEven, true, &mut flags), (-0.0_f64).to_bits());
        assert_eq!(flags, INEXACT);
    }

    fn isqrt(value: u128) -> u128 {
        if value == 0 {
            return 0;
        }
        let mut estimate = 1_u128 << (128 - value.leading_zeros()).div_ceil(2);
        loop {
            let next = u128::midpoint(estimate, value / estimate);
            if next >= estimate {
                return estimate;
            }
            estimate = next;
        }
    }

    struct SqrtReference {
        bits: u64,
        sticky_only: bool,
    }

    fn sqrt_reference(format: Format, operand: u64, rounding: Rounding) -> SqrtReference {
        let value = unpack(format, operand);
        let odd = value.exponent & 1 != 0;
        let significand = if odd { value.significand << 1 } else { value.significand };
        let exponent = (if odd { value.exponent - 1 } else { value.exponent }) / 2;
        let radicand = u128::from(significand) << LEAD_BIT;
        let root = isqrt(radicand);
        let remainder = radicand - root * root;
        let dropped = format.dropped_bits();
        let low = u64::try_from(root & ((1_u128 << dropped) - 1)).unwrap();
        let mut kept = u64::try_from(root >> dropped).unwrap();
        let half = 1_u64 << (dropped - 1);
        let inexact = low != 0 || remainder != 0;
        let up = match rounding {
            Rounding::TieEven => low > half || (low == half && (remainder != 0 || kept & 1 == 1)),
            Rounding::Up => inexact,
            Rounding::TowardZero | Rounding::Down => false,
            Rounding::TieAway => low >= half,
        };
        kept += u64::from(up);
        let mut field = exponent + format.bias();
        if kept >> (format.fraction_bits() + 1) != 0 {
            kept >>= 1;
            field += 1;
        }
        let bits = (u64::try_from(field).unwrap() << format.fraction_bits()) | (kept & format.fraction_mask());
        SqrtReference { bits, sticky_only: low == 0 && remainder != 0 }
    }

    #[test]
    fn square_roots_round_correctly_even_when_only_the_remainder_is_inexact() {
        let mut random = Random(SEED ^ 3);
        let mut sticky_cases = 0;
        for format in [SINGLE, DOUBLE] {
            for _ in 0..CASES * 4 {
                let operand = random.operand(format) & !format.sign();
                if format.is_nan(operand) || format.is_infinity(operand) || format.is_zero(operand) {
                    continue;
                }
                for rounding in ROUNDS {
                    let mut flags = 0;
                    let reference = sqrt_reference(format, operand, rounding);
                    assert_eq!(sqrt(format, operand, rounding, &mut flags), reference.bits, "{operand:x} {rounding:?}");
                    sticky_cases += u32::from(reference.sticky_only);
                }
            }
        }
        assert!(sticky_cases > 0);
    }

    const ROOT_EDGE_MANTISSAS: [u64; 8] = [1 << 31, (1 << 31) + 1, 3 << 30, (1 << 32) - 2, (1 << 32) - 1, 0x8000_0000, 0xb504_f333, 0xdead_beef];

    fn assert_integer_root(significand: u64) {
        let radicand = u128::from(significand) << LEAD_BIT;
        let root = isqrt(radicand);
        let (found, inexact) = sqrt_root(significand);
        assert_eq!(u128::from(found), root, "{significand:x}");
        assert_eq!(inexact, radicand != root * root, "{significand:x}");
    }

    #[test]
    fn integer_square_roots_are_exact_at_perfect_squares_and_their_neighbours() {
        let mut random = Random(SEED ^ 5);
        for base in ROOT_EDGE_MANTISSAS {
            for offset in 0..4_u64 {
                let mantissa = base + offset;
                let Some(square) = mantissa.checked_mul(mantissa) else { continue };
                for significand in [square - 1, square, square + 1] {
                    assert_integer_root(significand);
                }
            }
        }
        for significand in [1_u64 << 62, (1 << 62) + 1, (1 << 63) - 1, 1 << 63, u64::MAX - 1] {
            assert_integer_root(significand);
        }
        for _ in 0..CASES * 4 {
            assert_integer_root(random.next() | (1 << 62));
        }
    }
}
