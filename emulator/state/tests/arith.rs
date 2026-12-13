use std::vec::Vec;

use kwemu_state::arith::{self, EXTEND_SXTW, EXTEND_UXTX, SHIFT_ASR, SHIFT_LSL, SHIFT_LSR, SHIFT_ROR};
use kwemu_state::field::{self, LOW_WORD_MASK};
use kwemu_state::specification;

const RANDOM_CASES: usize = 400_000;
const SEED: u64 = 0x9e37_79b9_7f4a_7c15;
const XORSHIFT_LEFT: u32 = 13;
const XORSHIFT_RIGHT: u32 = 7;
const XORSHIFT_BACK: u32 = 17;
const MULTIPLIER: u64 = 0x2545_f491_4f6c_dd1d;
const EDGE_BASES: [u64; 9] = [
    0,
    1,
    0x7fff_ffff,
    0x8000_0000,
    0xffff_ffff,
    0x1_0000_0000,
    i64::MIN.cast_unsigned(),
    i64::MAX.cast_unsigned(),
    u64::MAX,
];
const WIDE_FIELD_LIMIT: u32 = 64;
const NARROW_FIELD_LIMIT: u32 = 32;
const OPC_SBFM: u32 = 0;
const OPC_BFM: u32 = 1;
const OPC_UBFM: u32 = 2;
const MAX_EXTEND_SHIFT: u32 = 4;
const EXTEND_OPTIONS: u32 = 8;
const SHIFT_KINDS: [u32; 4] = [SHIFT_LSL, SHIFT_LSR, SHIFT_ASR, SHIFT_ROR];
const AMOUNT_LIMIT: u32 = 70;
const EDGE_STEP_MASK: u64 = 0x3;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << XORSHIFT_LEFT;
        self.0 ^= self.0 >> XORSHIFT_RIGHT;
        self.0 ^= self.0 << XORSHIFT_BACK;
        self.0.wrapping_mul(MULTIPLIER)
    }
}

fn edge_values() -> Vec<u64> {
    let mut values = Vec::new();
    for base in EDGE_BASES {
        for offset in 0..=EDGE_STEP_MASK {
            values.push(base.wrapping_add(offset));
            values.push(base.wrapping_sub(offset));
        }
    }
    values.sort_unstable();
    values.dedup();
    values
}

fn pairs() -> Vec<(u64, u64)> {
    let edges = edge_values();
    let mut pairs = Vec::new();
    for &a in &edges {
        for &b in &edges {
            pairs.push((a, b));
        }
    }
    let mut random = Random(SEED);
    for _ in 0..RANDOM_CASES {
        pairs.push((random.next(), random.next()));
    }
    pairs
}

fn narrow(wide: bool, value: u64) -> u64 {
    if wide { value } else { value & LOW_WORD_MASK }
}

#[test]
fn add_with_carry_equals_the_two_width_specification() {
    for (a, b) in pairs() {
        for wide in [true, false] {
            for carry in [false, true] {
                assert_eq!(
                    arith::add_with_carry(wide, a, b, carry),
                    specification::add_with_carry(wide, a, b, carry),
                    "{wide} {a:x} {b:x} {carry}"
                );
            }
            assert_eq!(
                arith::add_sub(wide, a, b, true),
                specification::add_sub(wide, a, b, true),
                "{wide} {a:x} {b:x}"
            );
            assert_eq!(arith::add_sub(wide, a, b, false), specification::add_sub(wide, a, b, false));
        }
    }
}

#[test]
fn the_shifted_carry_form_of_a_narrow_sum_equals_the_unshifted_inverted_form() {
    for (a, b) in pairs() {
        let direct = arith::add_flags(a << 32, !(b << 32), 1);
        let carried = arith::add_flags(a << 32, (!b) << 32, 1 << 32);
        assert_eq!(direct.nzcv, carried.nzcv, "{a:x} {b:x}");
        assert_eq!(direct.result >> 32, carried.result >> 32);
    }
}

#[test]
fn logical_flags_equal_the_specification() {
    for (a, _) in pairs() {
        for wide in [true, false] {
            assert_eq!(arith::nz_logic(wide, a), specification::nz_logic(wide, a), "{wide} {a:x}");
        }
    }
}

#[test]
fn shifts_and_rotates_equal_the_specification_for_every_amount_and_any_high_bits() {
    for (value, _) in pairs() {
        for wide in [true, false] {
            for kind in SHIFT_KINDS {
                for amount in 0..AMOUNT_LIMIT {
                    assert_eq!(
                        arith::shift_reg(wide, value, kind, amount),
                        narrow(wide, specification::shift_reg(wide, value, kind, amount)),
                        "{wide} {kind} {amount} {value:x}"
                    );
                }
            }
        }
    }
}

#[test]
fn extended_operands_equal_the_specification() {
    for (value, _) in pairs() {
        for option in 0..EXTEND_OPTIONS {
            for shift in 0..=MAX_EXTEND_SHIFT {
                assert_eq!(
                    arith::extend_reg(value, option, shift),
                    specification::extend_reg(value, option, shift),
                    "{option} {shift} {value:x}"
                );
            }
        }
    }
    assert_eq!(arith::extend_reg(0x8000_0000, EXTEND_SXTW, 1), (u64::MAX << 31) << 1);
    assert_eq!(arith::extend_reg(u64::MAX, EXTEND_UXTX, MAX_EXTEND_SHIFT), u64::MAX << MAX_EXTEND_SHIFT);
}

#[test]
fn loads_extend_by_sign_shift_and_width() {
    for (value, _) in pairs() {
        for (bits, sign_shift) in [(8_u32, 56_u32), (16, 48), (32, 32)] {
            let signed = field::sign_extend(value, bits);
            assert_eq!(arith::load_extend(value, sign_shift, false), signed, "{bits} {value:x}");
            assert_eq!(arith::load_extend(value, sign_shift, true), signed & LOW_WORD_MASK);
        }
    }
}

fn field_grid(wide: bool) -> Vec<(u32, u32)> {
    let limit = if wide { WIDE_FIELD_LIMIT } else { NARROW_FIELD_LIMIT };
    let mut fields = Vec::new();
    for rotation in 0..limit {
        for stop in 0..limit {
            fields.push((rotation, stop));
        }
    }
    fields
}

#[test]
fn bitfield_moves_equal_the_mask_based_specification_for_every_encoding() {
    let edges = edge_values();
    for wide in [true, false] {
        for (rotation, stop) in field_grid(wide) {
            for &source in &edges {
                for &old in edges.iter().step_by(5) {
                    let (old, source) = (narrow(wide, old), narrow(wide, source));
                    for opc in [OPC_SBFM, OPC_BFM, OPC_UBFM] {
                        let expected = specification::bitfield(wide, opc, (old, source), (rotation, stop));
                        let actual = arith::bitfield(wide, opc, (old, source), (rotation, stop));
                        assert_eq!(
                            Some(actual),
                            expected.map(|value| narrow(wide, value)),
                            "{wide} {opc} {rotation} {stop} {old:x} {source:x}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn extracts_equal_the_specification() {
    for (high, low) in pairs() {
        for wide in [true, false] {
            let limit = if wide { WIDE_FIELD_LIMIT } else { NARROW_FIELD_LIMIT };
            for lsb in 0..limit {
                let (high, low) = (narrow(wide, high), narrow(wide, low));
                assert_eq!(
                    arith::extr(high, low, lsb, arith::width_shift(wide)),
                    narrow(wide, specification::extr(wide, (high, low), lsb)),
                    "{wide} {lsb} {high:x} {low:x}"
                );
            }
        }
    }
}

#[test]
fn divisions_equal_the_specification_on_registers_and_mask_their_operands_on_their_own() {
    for (a, b) in pairs() {
        for wide in [true, false] {
            let (x, y) = (narrow(wide, a), narrow(wide, b));
            assert_eq!(arith::udiv(wide, x, y), specification::udiv(wide, x, y), "{wide} {x:x} {y:x}");
            assert_eq!(arith::sdiv(wide, x, y), specification::sdiv(wide, x, y), "{wide} {x:x} {y:x}");
            assert_eq!(arith::udiv(wide, a, b), arith::udiv(wide, x, y));
            assert_eq!(arith::sdiv(wide, a, b), arith::sdiv(wide, x, y));
        }
    }
}

#[test]
fn reversals_and_counts_equal_the_specification() {
    for (a, _) in pairs() {
        let narrowed = a & LOW_WORD_MASK;
        assert_eq!(arith::rbit(true, a), a.reverse_bits());
        assert_eq!(arith::rbit(false, a), u64::from(field::low_word(a).reverse_bits()));
        assert_eq!(arith::rev16(true, a), specification::rev16(a));
        assert_eq!(arith::rev16(false, narrowed), specification::rev16(narrowed));
        assert_eq!(arith::rev32(true, a), specification::rev32(a));
        assert_eq!(arith::rev32(false, a), u64::from(field::low_word(a).swap_bytes()));
        assert_eq!(arith::rev64(a), a.swap_bytes());
        assert_eq!(arith::clz(true, a), u64::from(a.leading_zeros()));
        assert_eq!(arith::clz(false, a), u64::from(field::low_word(a).leading_zeros()));
        assert_eq!(arith::cls(true, a), specification::cls(true, a));
        assert_eq!(arith::cls(false, a), specification::cls(false, a));
    }
}

#[test]
fn multiply_add_equals_the_specification() {
    let mut random = Random(SEED);
    for (n, m) in pairs() {
        let accumulator = random.next();
        let long = [(true, n), (false, m)];
        for wide in [true, false] {
            for subtract in [false, true] {
                let expected = specification::accumulate(accumulator, n.wrapping_mul(m), subtract);
                assert_eq!(
                    arith::madd(wide, accumulator, n, m, subtract),
                    narrow(wide, expected),
                    "{n:x} {m:x}"
                );
                for (signed, _) in long {
                    let product = specification::long_product(n, m, signed);
                    assert_eq!(
                        arith::maddl(accumulator, n, m, subtract, signed),
                        specification::accumulate(accumulator, product, subtract),
                        "{signed} {n:x} {m:x}"
                    );
                }
            }
        }
    }
}

#[test]
fn high_multiplies_equal_the_wide_product() {
    for (a, b) in pairs() {
        assert_eq!(arith::umulh(a, b), specification::umulh(a, b), "{a:x} {b:x}");
        assert_eq!(arith::smulh(a, b), specification::smulh(a, b), "{a:x} {b:x}");
    }
}

#[test]
fn a_zero_divisor_and_the_most_negative_over_minus_one_follow_the_architecture() {
    assert_eq!(arith::udiv(true, 5, 0), 0);
    assert_eq!(arith::sdiv(false, 5, 0), 0);
    assert_eq!(arith::sdiv(true, 1 << 63, u64::MAX), 1 << 63);
    assert_eq!(arith::sdiv(false, 1 << 31, 0xffff_ffff), 1 << 31);
    assert_eq!(arith::sdiv(true, (-7_i64).cast_unsigned(), 2), (-3_i64).cast_unsigned());
}
