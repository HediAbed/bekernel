use crate::field::LOW_WORD_MASK;
use crate::{arith, specification};

const WIDE_FIELD_LIMIT: u32 = 64;
const NARROW_FIELD_LIMIT: u32 = 32;
const SHIFT_KIND_LIMIT: u32 = 3;
const EXTEND_OPTION_LIMIT: u32 = 7;
const MAX_EXTEND_SHIFT: u32 = 4;
const BITFIELD_OPCODE_LIMIT: u32 = 2;
const MIN_WIDE: u64 = 1 << 63;
const MIN_NARROW: u64 = 1 << 31;

fn register(wide: bool) -> u64 {
    let value: u64 = kani::any();
    if wide { value } else { value & LOW_WORD_MASK }
}

#[kani::proof]
fn add_with_carry_equals_the_specification() {
    let (wide, a, b, carry): (bool, u64, u64, bool) = (kani::any(), kani::any(), kani::any(), kani::any());
    assert_eq!(arith::add_with_carry(wide, a, b, carry), specification::add_with_carry(wide, a, b, carry));
}

#[kani::proof]
fn add_sub_equals_the_specification() {
    let (wide, a, b, subtract): (bool, u64, u64, bool) = (kani::any(), kani::any(), kani::any(), kani::any());
    assert_eq!(arith::add_sub(wide, a, b, subtract), specification::add_sub(wide, a, b, subtract));
}

#[kani::proof]
fn logical_flags_equal_the_specification() {
    let (wide, result): (bool, u64) = (kani::any(), kani::any());
    assert_eq!(arith::nz_logic(wide, result), specification::nz_logic(wide, result));
}

#[kani::proof]
fn shifts_equal_the_specification_for_any_amount() {
    let (wide, value, kind, amount): (bool, u64, u32, u32) =
        (kani::any(), kani::any(), kani::any(), kani::any());
    kani::assume(kind <= SHIFT_KIND_LIMIT);
    let expected = specification::shift_reg(wide, value, kind, amount);
    let expected = if wide { expected } else { expected & LOW_WORD_MASK };
    assert_eq!(arith::shift_reg(wide, value, kind, amount), expected);
}

#[kani::proof]
fn extended_operands_equal_the_specification() {
    let (value, option, shift): (u64, u32, u32) = (kani::any(), kani::any(), kani::any());
    kani::assume(option <= EXTEND_OPTION_LIMIT && shift <= MAX_EXTEND_SHIFT);
    assert_eq!(arith::extend_reg(value, option, shift), specification::extend_reg(value, option, shift));
}

#[kani::proof]
#[kani::unwind(8)]
fn bitfield_moves_equal_the_mask_based_specification() {
    let wide: bool = kani::any();
    let (destination, source) = (register(wide), register(wide));
    let (opc, rotation, stop): (u32, u32, u32) = (kani::any(), kani::any(), kani::any());
    let limit = if wide { WIDE_FIELD_LIMIT } else { NARROW_FIELD_LIMIT };
    kani::assume(opc <= BITFIELD_OPCODE_LIMIT && rotation < limit && stop < limit);
    let expected = specification::bitfield(wide, opc, (destination, source), (rotation, stop));
    let expected = expected.map(|value| if wide { value } else { value & LOW_WORD_MASK });
    assert_eq!(Some(arith::bitfield(wide, opc, (destination, source), (rotation, stop))), expected);
}

#[kani::proof]
fn extracts_equal_the_specification() {
    let wide: bool = kani::any();
    let (high, low) = (register(wide), register(wide));
    let lsb: u32 = kani::any();
    kani::assume(lsb < if wide { WIDE_FIELD_LIMIT } else { NARROW_FIELD_LIMIT });
    let expected = specification::extr(wide, (high, low), lsb);
    let expected = if wide { expected } else { expected & LOW_WORD_MASK };
    assert_eq!(arith::extr(high, low, lsb, arith::width_shift(wide)), expected);
}

#[kani::proof]
fn a_zero_divisor_gives_zero_in_both_widths_whatever_the_dividend() {
    let (wide, a, high_bits): (bool, u64, u64) = (kani::any(), kani::any(), kani::any());
    let zero = if wide { 0 } else { high_bits & !LOW_WORD_MASK };
    assert_eq!(arith::udiv(wide, a, zero), 0);
    assert_eq!(arith::sdiv(wide, a, zero), 0);
}

#[kani::proof]
fn the_most_negative_value_over_minus_one_is_itself() {
    assert_eq!(arith::sdiv(true, MIN_WIDE, u64::MAX), MIN_WIDE);
    assert_eq!(arith::sdiv(false, MIN_NARROW, LOW_WORD_MASK), MIN_NARROW);
}

#[kani::proof]
fn byte_reversals_and_counts_equal_the_specification() {
    let wide: bool = kani::any();
    let a = register(wide);
    assert_eq!(arith::rev16(wide, a), specification::rev16(a));
    assert_eq!(arith::rev32(true, a), specification::rev32(a));
    assert_eq!(arith::cls(wide, a), specification::cls(wide, a));
}

#[kani::proof]
fn multiply_add_equals_the_specification() {
    let (wide, subtract): (bool, bool) = (kani::any(), kani::any());
    let (accumulator, n, m): (u64, u64, u64) = (kani::any(), kani::any(), kani::any());
    let product = specification::accumulate(accumulator, n.wrapping_mul(m), subtract);
    let product = if wide { product } else { product & LOW_WORD_MASK };
    assert_eq!(arith::madd(wide, accumulator, n, m, subtract), product);
}
