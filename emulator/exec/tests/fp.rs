#![allow(clippy::unwrap_used)]

use kwemu_exec::families::fp::arith::{
    DZC, FixedPoint, IDC, IOC, IXC, OFC, Rounding, UFC, abs, add, compare, compare_equal, compare_greater,
    compare_greater_equal, convert, div, expand_immediate, from_fixed, max, max_num, min, min_num, mul,
    mul_add, mulx, negate, recip_estimate, recip_estimate_int, recip_exponent, round_int, rsqrt_estimate,
    rsqrt_estimate_int, sqrt, sub, to_fixed,
};
use kwemu_exec::shared::fpu::{DOUBLE, HALF, SINGLE};
use kwemu_exec::testing::Machine;
use kwemu_state::Exit;
use kwemu_state::flags::{C, N, V, Z};
use kwemu_state::status::{FPCR_AHP, FPCR_DN, FPCR_FZ, FPCR_RMODE_SHIFT};

const START: u64 = 0x4000;
const ROUND_PLUS: u32 = 1 << FPCR_RMODE_SHIFT;

fn single(value: f32) -> u64 {
    u64::from(value.to_bits())
}

fn double(value: f64) -> u64 {
    value.to_bits()
}

fn machine() -> Machine {
    let mut machine = Machine::new(0);
    machine.regs.pc = START;
    machine
}

fn step(machine: &mut Machine, word: u32) -> Exit {
    machine.run(word).unwrap()
}

#[test]
fn nan_operands_propagate_quieted_and_signalling_ones_win() {
    let mut flags = 0;
    let signalling = 0xff80_1234;
    let quiet = 0x7fc0_0042;
    assert_eq!(add(SINGLE, quiet, signalling, 0, &mut flags), 0xffc0_1234);
    assert_eq!(flags, IOC);
    flags = 0;
    assert_eq!(mul(SINGLE, single(1.0), quiet, 0, &mut flags), quiet);
    assert_eq!(flags, 0);
    assert_eq!(sub(SINGLE, quiet, single(1.0), FPCR_DN, &mut flags), 0x7fc0_0000);
    assert_eq!(sub(SINGLE, single(1.0), quiet | 0x8000_0000, 0, &mut flags), 0xffc0_0042);
}

#[test]
fn fused_multiply_add_puts_the_addend_first() {
    let quiet = 0x7fc0_0042;
    let mut flags = 0;
    assert_eq!(mul_add(SINGLE, quiet, single(f32::INFINITY), 0, 0, &mut flags), 0x7fc0_0000);
    assert_eq!(flags, IOC);
    flags = 0;
    assert_eq!(mul_add(SINGLE, quiet, 0x7fc0_0001, single(1.0), 0, &mut flags), quiet);
    assert_eq!(mul_add(SINGLE, quiet, single(2.0), 0x7f80_0007, 0, &mut flags), 0x7fc0_0007);
    assert_eq!(flags, IOC);
}

#[test]
fn conversions_keep_the_top_payload_bits() {
    let mut flags = 0;
    let wide = convert(DOUBLE, SINGLE, 0xff81_2340, Rounding::TieEven, 0, &mut flags);
    assert_eq!(wide, 0xfff8_0000_0000_0000 | (0x12340 << 29));
    assert_eq!(convert(SINGLE, DOUBLE, 0x7ff0_0000_2000_0000, Rounding::TieEven, 0, &mut flags), 0x7fc0_0001);
    assert_eq!(convert(HALF, SINGLE, 0x7f80_2000, Rounding::TieEven, 0, &mut flags), 0x7e01);
}

#[test]
fn tininess_is_detected_before_rounding() {
    let below = 0x007f_ffff;
    let up = single(1.0) + 1;
    let mut flags = 0;
    assert_eq!(mul(SINGLE, below, up, 0, &mut flags), 0x0080_0000);
    assert_eq!(flags, UFC | IXC);
    flags = 0;
    assert_eq!(mul(SINGLE, 0x0080_0001, single(1.0) - 1, 0, &mut flags), 0x0080_0000);
    assert_eq!(flags, IXC);
    flags = 0;
    assert_eq!(mul(SINGLE, 0x0080_0001, 0x3f7f_fffe, 0, &mut flags), 0x0080_0000);
    assert_eq!(flags, UFC | IXC);
    flags = 0;
    assert_eq!(mul(SINGLE, single(2.0_f32.powi(-100)), single(2.0_f32.powi(-48)), 0, &mut flags), 2);
    assert_eq!(flags, 0);
}

#[test]
fn flush_to_zero_reads_denormals_as_zero_and_flushes_tiny_results() {
    let mut flags = 0;
    assert_eq!(mul(SINGLE, 0x007f_ffff, single(1.0) + 1, FPCR_FZ, &mut flags), 0);
    assert_eq!(flags, IDC);
    flags = 0;
    assert_eq!(mul(SINGLE, 0x0080_0001, 0x3f7f_fffe, FPCR_FZ, &mut flags), 0);
    assert_eq!(flags, UFC);
    flags = 0;
    assert_eq!(mul(SINGLE, 0x0080_0001, 0x3f7f_fffe, FPCR_FZ | ROUND_PLUS, &mut flags), 0);
    assert_eq!(flags, UFC);
    flags = 0;
    assert_eq!(
        mul(SINGLE, single(-2.0_f32.powi(-100)), single(2.0_f32.powi(-30)), FPCR_FZ, &mut flags),
        0x8000_0000
    );
    assert_eq!(flags, UFC);
    flags = 0;
    assert_eq!(div(SINGLE, single(1.0), 0x8000_0001, FPCR_FZ, &mut flags), single(f32::NEG_INFINITY));
    assert_eq!(flags, IDC | DZC);
    flags = 0;
    assert_eq!(sqrt(SINGLE, 0x8000_0001, FPCR_FZ, &mut flags), 0x8000_0000);
    assert_eq!(flags, IDC);
    flags = 0;
    assert_eq!(
        convert(SINGLE, DOUBLE, double(2.0_f64.powi(-126)) - 1, Rounding::TieEven, FPCR_FZ, &mut flags),
        0
    );
    assert_eq!(flags, UFC);
}

#[test]
fn minimum_maximum_and_compare_follow_the_pseudocode() {
    let mut flags = 0;
    let quiet = 0x7ff8_0000_0000_0009;
    assert_eq!(max(DOUBLE, double(-0.0), double(0.0), 0, &mut flags), double(0.0));
    assert_eq!(min(DOUBLE, double(0.0), double(-0.0), 0, &mut flags), double(-0.0));
    assert_eq!(max(DOUBLE, double(1.0), quiet, 0, &mut flags), quiet);
    assert_eq!(max_num(DOUBLE, double(1.0), quiet, 0, &mut flags), double(1.0));
    assert_eq!(min_num(DOUBLE, quiet, double(-5.0), 0, &mut flags), double(-5.0));
    assert_eq!(flags, 0);
    assert_eq!(max_num(DOUBLE, quiet, 0x7ff0_0000_0000_0001, 0, &mut flags), 0x7ff8_0000_0000_0001);
    assert_eq!(flags, IOC);
    flags = 0;
    assert_eq!(compare(DOUBLE, quiet, double(1.0), false, 0, &mut flags), C | V);
    assert_eq!(flags, 0);
    assert_eq!(compare(DOUBLE, quiet, double(1.0), true, 0, &mut flags), C | V);
    assert_eq!(flags, IOC);
    assert_eq!(compare(DOUBLE, double(-0.0), 0, false, 0, &mut flags), Z | C);
    assert_eq!(compare(DOUBLE, double(-1.0), 0, false, 0, &mut flags), N);
    assert_eq!(compare(DOUBLE, double(1.0), 0, false, 0, &mut flags), C);
    flags = 0;
    assert_eq!(compare(DOUBLE, 1, 0, false, FPCR_FZ, &mut flags), Z | C);
    assert_eq!(flags, IDC);
    assert!(compare_equal(SINGLE, 0x8000_0000, 0, 0, &mut flags));
    assert!(compare_greater_equal(SINGLE, 0x8000_0000, 0, 0, &mut flags));
    assert!(!compare_greater(SINGLE, 0x8000_0000, 0, 0, &mut flags));
    assert_eq!(mulx(DOUBLE, double(f64::INFINITY), 0, 0, &mut flags), double(2.0));
    assert_eq!(mulx(DOUBLE, double(-0.0), double(f64::INFINITY), 0, &mut flags), double(-2.0));
    assert_eq!(abs(SINGLE, 0xffc0_0001), 0x7fc0_0001);
    assert_eq!(negate(SINGLE, 0x7fc0_0001), 0xffc0_0001);
}

fn fixed(width: u32, fraction_bits: u32, unsigned: bool) -> FixedPoint {
    FixedPoint { width, fraction_bits, unsigned }
}

#[test]
fn float_to_integer_saturates_and_rounds_in_every_mode() {
    let mut flags = 0;
    let zero = Rounding::Zero;
    assert_eq!(to_fixed(DOUBLE, 0x7ff8_0000_0000_0000, fixed(64, 0, true), zero, 0, &mut flags), 0);
    assert_eq!(flags, IOC);
    flags = 0;
    assert_eq!(to_fixed(DOUBLE, double(-3e9), fixed(32, 0, true), zero, 0, &mut flags), 0);
    assert_eq!(to_fixed(DOUBLE, double(-3e9), fixed(32, 0, false), zero, 0, &mut flags), 0x8000_0000);
    assert_eq!(to_fixed(DOUBLE, double(5e9), fixed(32, 0, true), zero, 0, &mut flags), 0xffff_ffff);
    assert_eq!(to_fixed(DOUBLE, double(-1.0), fixed(64, 0, true), zero, 0, &mut flags), 0);
    assert_eq!(flags, IOC);
    flags = 0;
    assert_eq!(to_fixed(DOUBLE, double(-0.4), fixed(64, 0, true), Rounding::TieEven, 0, &mut flags), 0);
    assert_eq!(flags, IXC);
    let negative_half = single(-2.5);
    let narrow = fixed(32, 0, false);
    assert_eq!(to_fixed(SINGLE, negative_half, narrow, Rounding::TieAway, 0, &mut flags), 0xffff_fffd);
    assert_eq!(to_fixed(SINGLE, negative_half, narrow, Rounding::TieEven, 0, &mut flags), 0xffff_fffe);
    assert_eq!(to_fixed(SINGLE, negative_half, narrow, Rounding::NegInf, 0, &mut flags), 0xffff_fffd);
    assert_eq!(to_fixed(SINGLE, single(2.5), narrow, Rounding::PosInf, 0, &mut flags), 3);
    assert_eq!(
        to_fixed(DOUBLE, double(-2.0_f64.powi(63)), fixed(64, 0, false), zero, 0, &mut flags),
        1 << 63
    );
    assert_eq!(
        to_fixed(DOUBLE, double(2.0_f64.powi(64)) - 1, fixed(64, 0, true), zero, 0, &mut flags),
        0xffff_ffff_ffff_f800
    );
    assert_eq!(to_fixed(SINGLE, single(2.5), fixed(32, 2, false), zero, 0, &mut flags), 10);
    assert_eq!(to_fixed(DOUBLE, double(1.0), fixed(64, 63, true), zero, 0, &mut flags), 1 << 63);
    flags = 0;
    assert_eq!(to_fixed(DOUBLE, double(1.0), fixed(64, 64, true), zero, 0, &mut flags), u64::MAX);
    assert_eq!(flags, IOC);
}

#[test]
fn integer_to_float_rounds_with_the_fpcr_mode_and_scales() {
    let mut flags = 0;
    let nearest = Rounding::TieEven;
    assert_eq!(from_fixed(SINGLE, 1, fixed(32, 2, false), nearest, 0, &mut flags), single(0.25));
    assert_eq!(from_fixed(SINGLE, 0xffff_ffff, fixed(32, 0, false), nearest, 0, &mut flags), single(-1.0));
    assert_eq!(
        from_fixed(SINGLE, 0xffff_ffff, fixed(32, 0, true), nearest, 0, &mut flags),
        single(4_294_967_296.0)
    );
    assert_eq!(
        from_fixed(DOUBLE, 1 << 63, fixed(64, 0, false), nearest, 0, &mut flags),
        double(-2.0_f64.powi(63))
    );
    assert_eq!(from_fixed(DOUBLE, 1, fixed(64, 64, true), nearest, 0, &mut flags), double(2.0_f64.powi(-64)));
    assert_eq!(round_int(SINGLE, single(2.5), Rounding::TieAway, false, 0, &mut flags), single(3.0));
    assert_eq!(round_int(SINGLE, single(-0.4), nearest, true, 0, &mut flags), single(-0.0));
    assert_eq!(round_int(SINGLE, single(-0.4), Rounding::NegInf, true, 0, &mut flags), single(-1.0));
    assert_eq!(round_int(SINGLE, 0x7f80_0001, Rounding::Zero, false, 0, &mut flags), 0x7fc0_0001);
}

#[test]
fn half_precision_and_the_alternative_format() {
    let mut flags = 0;
    let nearest = Rounding::TieEven;
    assert_eq!(convert(SINGLE, HALF, 0x7bff, nearest, 0, &mut flags), single(65504.0));
    assert_eq!(convert(SINGLE, HALF, 0x7c00, nearest, FPCR_AHP, &mut flags), single(65536.0));
    assert_eq!(convert(SINGLE, HALF, 0x7fff, nearest, FPCR_AHP, &mut flags), single(131_008.0));
    assert_eq!(convert(SINGLE, HALF, 1, nearest, FPCR_FZ, &mut flags), single(2.0_f32.powi(-24)));
    assert_eq!(flags, 0);
    assert_eq!(convert(HALF, SINGLE, single(65520.0), nearest, 0, &mut flags), 0x7c00);
    assert_eq!(flags, OFC | IXC);
    flags = 0;
    assert_eq!(convert(HALF, SINGLE, single(65520.0), Rounding::Zero, 0, &mut flags), 0x7bff);
    flags = 0;
    assert_eq!(convert(HALF, SINGLE, single(65520.0), nearest, FPCR_AHP, &mut flags), 0x7c00);
    assert_eq!(flags, IXC);
    flags = 0;
    assert_eq!(convert(HALF, DOUBLE, double(-1e6), nearest, FPCR_AHP, &mut flags), 0xffff);
    assert_eq!(flags, IOC);
    flags = 0;
    assert_eq!(convert(HALF, SINGLE, 0xffc0_0000, nearest, FPCR_AHP, &mut flags), 0x8000);
    assert_eq!(flags, IOC);
    flags = 0;
    assert_eq!(convert(HALF, SINGLE, single(2.0_f32.powi(-24)), nearest, FPCR_FZ, &mut flags), 1);
    assert_eq!(convert(HALF, SINGLE, single(2.0_f32.powi(-25)) + 1, nearest, 0, &mut flags), 1);
    assert_eq!(flags, UFC | IXC);
    flags = 0;
    assert_eq!(convert(SINGLE, DOUBLE, double(1.0) + 1, Rounding::Odd, 0, &mut flags), 0x3f80_0001);
    assert_eq!(flags, IXC);
    assert_eq!(convert(SINGLE, DOUBLE, double(1e300), Rounding::Odd, 0, &mut flags), 0x7f7f_ffff);
    assert_eq!(expand_immediate(SINGLE, 0x00), single(2.0));
    assert_eq!(expand_immediate(DOUBLE, 0xc0), double(-0.125));
    assert_eq!(expand_immediate(SINGLE, 0x3f), single(31.0));
    assert_eq!(expand_immediate(DOUBLE, 0x70), double(1.0));
    assert_eq!(expand_immediate(HALF, 0x70), 0x3c00);
}

#[test]
fn estimates_follow_the_reference_tables() {
    let mut flags = 0;
    assert_eq!(recip_estimate_int(256), 511);
    assert_eq!(recip_estimate_int(511), 256);
    assert_eq!(rsqrt_estimate_int(128), 511);
    assert_eq!(rsqrt_estimate_int(511), 256);
    assert_eq!(recip_estimate(SINGLE, single(1.0), 0, &mut flags), single(0.998_046_9));
    assert_eq!(recip_estimate(SINGLE, 0, 0, &mut flags), single(f32::INFINITY));
    assert_eq!(flags, DZC);
    flags = 0;
    assert_eq!(rsqrt_estimate(SINGLE, single(4.0), 0, &mut flags), single(0.499_023_44));
    assert_eq!(rsqrt_estimate(SINGLE, single(-1.0), 0, &mut flags), 0x7fc0_0000);
    assert_eq!(flags, IOC);
    assert_eq!(recip_exponent(SINGLE, single(8.0), 0, &mut flags), single(0.25));
}

#[test]
fn single_add_zeroes_the_rest_of_the_destination_register() {
    let mut machine = machine();
    machine.set_vector(1, u128::MAX);
    machine.set_vector(2, 0x4000_0000);
    step(&mut machine, 0x1e22_2820);
    assert_eq!(machine.vector(0), 0xffff_ffff);
    assert_eq!(machine.regs.fpsr, 0);
    machine.set_vector(1, 0x7f80_0001);
    machine.regs.fpcr = FPCR_DN;
    step(&mut machine, 0x1e22_2820);
    assert_eq!(machine.vector(0), 0x7fc0_0000);
    assert_eq!(machine.regs.fpsr, IOC);
}

#[test]
fn general_register_moves_use_the_requested_half() {
    let mut machine = machine();
    machine.set_vector(1, (0x1111_2222_3333_4444_u128 << 64) | 0x5555_6666_7777_8888);
    step(&mut machine, 0x1e26_0022);
    assert_eq!(machine.regs.x[2], 0x7777_8888);
    step(&mut machine, 0x9e66_0022);
    assert_eq!(machine.regs.x[2], 0x5555_6666_7777_8888);
    step(&mut machine, 0x9eae_0022);
    assert_eq!(machine.regs.x[2], 0x1111_2222_3333_4444);
    machine.regs.x[3] = 0xaaaa_bbbb_cccc_dddd;
    step(&mut machine, 0x9eaf_0061);
    assert_eq!(machine.vector(1), (0xaaaa_bbbb_cccc_dddd_u128 << 64) | 0x5555_6666_7777_8888);
    step(&mut machine, 0x9e67_0061);
    assert_eq!(machine.vector(1), 0xaaaa_bbbb_cccc_dddd);
}

#[test]
fn encodings_outside_the_supported_set_are_illegal() {
    let words = [
        0x1ee2_2800,
        0x1ee0_4000,
        0x1ee2_0000,
        0x1e7e_0000,
        0x1e28_4000,
        0x1e63_4000,
        0x1e62_c000,
        0x1e23_4000,
        0x1e26_c000,
        0x1e20_9020,
        0x1e20_9800,
        0x1e2a_0000,
        0x1e02_0000,
        0x1e20_2001,
        0x1e20_6000,
        0x9e6e_0000,
        0x1ea0_0000,
        0x3e22_0000,
        0x9f00_0000,
    ];
    for word in words {
        let mut machine = machine();
        let before = machine.regs;
        assert_eq!(step(&mut machine, word), Exit::Trap, "{word:08x}");
        assert_eq!(machine.regs.v, before.v, "{word:08x}");
    }
}

#[test]
fn compare_instructions_set_flags_and_conditional_compare_honours_the_condition() {
    let mut machine = machine();
    machine.set_vector(1, u128::from(double(1.0)));
    machine.set_vector(2, u128::from(double(2.0)));
    step(&mut machine, 0x1e62_2020);
    assert_eq!(machine.regs.nzcv, N);
    machine.regs.nzcv = Z;
    step(&mut machine, 0x1e62_1425);
    assert_eq!(machine.regs.nzcv, 0x5000_0000);
    machine.regs.nzcv = 0;
    step(&mut machine, 0x1e62_1425);
    assert_eq!(machine.regs.nzcv, N);
}
