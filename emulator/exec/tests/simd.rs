#![allow(
    clippy::unwrap_used,
    clippy::cast_possible_truncation,
    clippy::unusual_byte_groupings,
    clippy::similar_names
)]

use kwemu_exec::testing::Machine;
use kwemu_state::status::FPSR_QC;
use kwemu_state::{Exit, Feature, TrapKind};

const START: u64 = 0x4000;
const BASE: u64 = 0x10_0000;
const PAGE: u64 = 4096;
const SECOND_PAGE: u64 = BASE + PAGE;
const READ_ONLY_PAGE: u64 = BASE + 2 * PAGE;
const ROUND_ZERO: u32 = 3 << 22;
const DEFAULT_NAN: u32 = 1 << 25;

fn machine() -> Machine {
    let mut machine = Machine::new(BASE);
    machine.regs.pc = START;
    machine.memory.map(2, true).unwrap();
    machine.memory.map(1, false).unwrap();
    machine
}

fn step(machine: &mut Machine, word: u32) -> Exit {
    machine.run(word).unwrap()
}

fn three_same(q: u32, u: u32, size: u32, opcode: u32) -> u32 {
    0x0e20_0400 | q << 30 | u << 29 | size << 22 | 2 << 16 | opcode << 11 | 1 << 5
}

fn scalar_three_same(u: u32, size: u32, opcode: u32) -> u32 {
    0x5e20_0400 | u << 29 | size << 22 | 2 << 16 | opcode << 11 | 1 << 5
}

fn two_register(q: u32, u: u32, size: u32, opcode: u32) -> u32 {
    0x0e20_0800 | q << 30 | u << 29 | size << 22 | opcode << 12 | 1 << 5
}

fn across(q: u32, u: u32, size: u32, opcode: u32) -> u32 {
    0x0e30_0800 | q << 30 | u << 29 | size << 22 | opcode << 12 | 1 << 5
}

fn shift(q: u32, u: u32, immediate: u32, opcode: u32) -> u32 {
    0x0f00_0400 | q << 30 | u << 29 | immediate << 16 | opcode << 11 | 1 << 5
}

fn copy(q: u32, op: u32, imm5: u32, imm4: u32) -> u32 {
    0x0e00_0400 | q << 30 | op << 29 | imm5 << 16 | imm4 << 11 | 1 << 5
}

fn multiple(q: u32, post: u32, load: u32, opcode: u32, size: u32) -> u32 {
    0x0c00_0000 | q << 30 | post << 23 | load << 22 | opcode << 12 | size << 10 | 3 << 5
}

fn single(q: u32, post: u32, load: u32, opcode: u32, parts: (u32, u32, u32)) -> u32 {
    let (select, size, structure_high) = parts;
    0x0d00_0000
        | q << 30
        | post << 23
        | load << 22
        | structure_high << 21
        | opcode << 13
        | select << 12
        | size << 10
        | 3 << 5
}

fn run_vector(word: u32, first: u128, second: u128) -> (Machine, u128) {
    let mut machine = machine();
    machine.set_vector(1, first);
    machine.set_vector(2, second);
    machine.set_vector(0, 0xdead_beef_dead_beef_dead_beef_dead_beef);
    assert_eq!(step(&mut machine, word), Exit::Next, "{word:08x}");
    let result = machine.vector(0);
    (machine, result)
}

fn bytes(values: [u8; 16]) -> u128 {
    u128::from_le_bytes(values)
}

fn assert_illegal(word: u32) {
    let mut machine = machine();
    assert_eq!(step(&mut machine, word), Exit::Trap, "{word:08x}");
    assert_eq!(machine.hart.trap_kind(), Some(TrapKind::Illegal), "{word:08x}");
    assert_eq!(machine.hart.trap_value, u64::from(word), "{word:08x}");
}

#[test]
fn saturating_add_clamps_and_sets_the_cumulative_flag_only_when_it_clamps() {
    let sqadd = three_same(1, 0, 0, 0b00001);
    let (machine, result) = run_vector(sqadd, bytes([0x7f; 16]), bytes([1; 16]));
    assert_eq!(result, bytes([0x7f; 16]));
    assert_eq!(machine.regs.fpsr & FPSR_QC, FPSR_QC);
    let (machine, result) = run_vector(sqadd, bytes([0x10; 16]), bytes([0x20; 16]));
    assert_eq!(result, bytes([0x30; 16]));
    assert_eq!(machine.regs.fpsr & FPSR_QC, 0);
    let uqsub = three_same(1, 1, 0, 0b00101);
    let (machine, result) = run_vector(uqsub, bytes([1; 16]), bytes([2; 16]));
    assert_eq!(result, 0);
    assert_eq!(machine.regs.fpsr & FPSR_QC, FPSR_QC);
}

#[test]
fn a_narrow_vector_result_clears_the_upper_half_and_a_scalar_result_clears_the_rest() {
    let add_64 = three_same(0, 0, 1, 0b10000);
    let (_, result) = run_vector(add_64, u128::MAX, u128::MAX);
    assert_eq!(result >> 64, 0);
    assert_eq!(result as u64, 0xfffe_fffe_fffe_fffe);
    let add_scalar = scalar_three_same(0, 3, 0b10000);
    let (_, result) = run_vector(add_scalar, u128::MAX, 1);
    assert_eq!(result, 0);
}

#[test]
fn register_shifts_use_the_signed_low_byte_and_saturate_to_the_type_limits() {
    let shift_signed = three_same(1, 0, 0, 0b01000);
    let (_, result) = run_vector(shift_signed, bytes([0x80; 16]), bytes([0x80; 16]));
    assert_eq!(result, bytes([0xff; 16]));
    let (_, result) = run_vector(shift_signed, bytes([0x7f; 16]), bytes([0x80; 16]));
    assert_eq!(result, 0);
    let (_, result) = run_vector(shift_signed, bytes([0x03; 16]), bytes([0x08; 16]));
    assert_eq!(result, 0);
    let shift_saturating = three_same(1, 0, 0, 0b01001);
    let (machine, result) = run_vector(shift_saturating, bytes([0x40; 16]), bytes([0x02; 16]));
    assert_eq!(result, bytes([0x7f; 16]));
    assert_eq!(machine.regs.fpsr & FPSR_QC, FPSR_QC);
    let shift_rounding = three_same(1, 0, 0, 0b01010);
    let (_, result) = run_vector(shift_rounding, bytes([0x05; 16]), bytes([0xff; 16]));
    assert_eq!(result, bytes([0x03; 16]));
}

#[test]
fn doubling_multiply_high_saturates_only_for_the_most_negative_square() {
    let multiply_high = three_same(1, 0, 1, 0b10110);
    let most_negative = 0x8000_8000_8000_8000_8000_8000_8000_8000_u128;
    let (machine, result) = run_vector(multiply_high, most_negative, most_negative);
    assert_eq!(result, 0x7fff_7fff_7fff_7fff_7fff_7fff_7fff_7fff);
    assert_eq!(machine.regs.fpsr & FPSR_QC, FPSR_QC);
    let multiply_high_rounding = three_same(1, 1, 2, 0b10110);
    let (machine, result) = run_vector(
        multiply_high_rounding,
        0x8000_0000_0000_0000_8000_0000_0000_0000,
        0x4000_0000_4000_0000_4000_0000_4000_0000,
    );
    assert_eq!(result, 0xc000_0000_0000_0000_c000_0000_0000_0000);
    assert_eq!(machine.regs.fpsr & FPSR_QC, 0);
}

#[test]
fn across_lane_reductions_wrap_or_widen_as_their_form_says() {
    let (_, sum) = run_vector(across(1, 0, 0, 0b11011), 0, bytes([0xff; 16]));
    assert_eq!(sum, 0);
    let mut machine = machine();
    machine.set_vector(1, bytes([0xff; 16]));
    assert_eq!(step(&mut machine, across(1, 1, 0, 0b00011)), Exit::Next);
    assert_eq!(machine.vector(0), 16 * 255);
    machine.set_vector(1, bytes([0x80; 16]));
    assert_eq!(step(&mut machine, across(1, 0, 0, 0b00011)), Exit::Next);
    assert_eq!(machine.vector(0), 0xf800);
    assert_illegal(across(0, 0, 2, 0b11011));
    assert_illegal(across(1, 0, 3, 0b11011));
}

#[test]
fn shifts_by_immediate_cover_the_element_width_and_the_insert_forms() {
    let ushr_64 = shift(1, 1, 0b100_0000, 0b00000);
    let (_, result) = run_vector(ushr_64, u128::MAX, 0);
    assert_eq!(result, 0);
    let sshr_8 = shift(1, 0, 0b0001_000, 0b00000);
    let (_, result) = run_vector(sshr_8, bytes([0x80; 16]), 0);
    assert_eq!(result, bytes([0xff; 16]));
    let sri = shift(1, 1, 0b0001_101, 0b01000);
    let (_, result) = run_vector(sri, bytes([0xff; 16]), 0);
    let expected = bytes(core::array::from_fn(|index| {
        let destination = 0xdead_beef_u32.to_le_bytes()[index % 4];
        destination & 0xe0 | 0x1f
    }));
    assert_eq!(result, expected);
}

#[test]
fn saturating_narrowing_clamps_negative_values_for_the_unsigned_form() {
    let sqxtun = two_register(0, 1, 0, 0b10010);
    let mut machine = machine();
    machine.set_vector(1, 0x8000_0000_0000_0000_7fff_ffff_ffff_ffff);
    assert_eq!(step(&mut machine, sqxtun), Exit::Next);
    assert_eq!(machine.vector(0), 0xff00_0000);
    assert_eq!(machine.regs.fpsr & FPSR_QC, FPSR_QC);
}

#[test]
fn the_second_narrowing_form_keeps_the_lower_half() {
    let xtn2 = two_register(1, 0, 0, 0b10010);
    let mut machine = machine();
    machine.set_vector(0, 0x1111_1111_1111_1111);
    machine.set_vector(1, bytes([0x01, 0x12, 0x03, 0x14, 0x05, 0x16, 0x07, 0x18, 0, 0, 0, 0, 0, 0, 0, 0]));
    assert_eq!(step(&mut machine, xtn2), Exit::Next);
    assert_eq!(machine.vector(0) as u64, 0x1111_1111_1111_1111);
    assert_eq!((machine.vector(0) >> 64) as u64, 0x0705_0301);
}

#[test]
fn reciprocal_estimates_follow_the_architecture_table() {
    let urecpe = two_register(1, 0, 2, 0b11100);
    let (_, result) = run_vector(urecpe, 0x8000_0000_7fff_ffff_ffff_ffff_0000_0000, 0);
    let (_, upper) = run_vector(urecpe, 0x8000_0000_7fff_ffff_ffff_ffff_0000_0000, 0);
    assert_eq!(result, upper);
    let (_, result) = run_vector(urecpe, 0x8000_0000_7fff_ffff_ffff_ffff_0000_0000, 0);
    assert_eq!(result as u32, 0xffff_ffff);
}

#[test]
fn table_lookup_zeroes_or_keeps_out_of_range_bytes_and_wraps_the_register_list() {
    let tbl = 0x4e00_0000 | 2 << 16 | 1 << 5;
    let tbx = tbl | 1 << 12;
    let table = bytes([10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25]);
    let indexes = bytes([0, 15, 16, 255, 3, 4, 200, 1, 2, 5, 6, 7, 8, 9, 10, 11]);
    let (_, result) = run_vector(tbl, table, indexes);
    assert_eq!(result, bytes([10, 25, 0, 0, 13, 14, 0, 11, 12, 15, 16, 17, 18, 19, 20, 21]));
    let (_, result) = run_vector(tbx, table, indexes);
    assert_eq!(result, bytes([10, 25, 0xad, 0xde, 13, 14, 0xad, 11, 12, 15, 16, 17, 18, 19, 20, 21]));
    let mut machine = machine();
    machine.set_vector(31, table);
    machine.set_vector(0, bytes([100; 16]));
    machine.set_vector(2, bytes([16; 16]));
    let wrapping = 0x4e00_2000 | 2 << 16 | 31 << 5 | 5;
    assert_eq!(step(&mut machine, wrapping), Exit::Next);
    assert_eq!(machine.vector(5), bytes([100; 16]));
}

#[test]
fn modified_immediates_expand_the_byte_mask_and_the_shifting_ones() {
    let movi_bytes = 0x2f00_e400 | 0b111 << 16 | 0b10101 << 5;
    let mut machine = machine();
    assert_eq!(step(&mut machine, movi_bytes), Exit::Next);
    assert_eq!(machine.vector(0), 0xffff_ffff_00ff_00ff);
    let mvni_ones = 0x2f00_c400 | 0b001 << 16 | 0b00010 << 5 | 4;
    assert_eq!(step(&mut machine, mvni_ones), Exit::Next);
    assert_eq!(machine.vector(4) as u32, !0x0000_22ff);
    let fmov_double = 0x6f00_f400 | 0b111 << 16 | 0b11111 << 5;
    assert_eq!(step(&mut machine, fmov_double), Exit::Next);
    assert_eq!(machine.vector(0) as u64, 0xbfff_0000_0000_0000_u64);
    assert_illegal(0x2f00_f400 | 0b111 << 16 | 0b11111 << 5);
}

#[test]
fn element_moves_extend_by_the_destination_width() {
    let mut machine = machine();
    machine.set_vector(1, bytes([0x80, 0x7f, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x81]));
    let smov_w = copy(0, 0, 0b00001, 0b0101);
    assert_eq!(step(&mut machine, smov_w), Exit::Next);
    assert_eq!(machine.regs.x[0], 0xffff_ff80);
    let smov_x = copy(1, 0, 0b11111, 0b0101);
    assert_eq!(step(&mut machine, smov_x), Exit::Next);
    assert_eq!(machine.regs.x[0], 0xffff_ffff_ffff_ff81);
    let umov = copy(0, 0, 0b00011, 0b0111);
    assert_eq!(step(&mut machine, umov), Exit::Next);
    assert_eq!(machine.regs.x[0], 0x7f);
    assert_illegal(copy(1, 0, 0b00001, 0b0111));
    assert_illegal(copy(0, 0, 0b10000, 0b0111));
}

#[test]
fn permutes_interleave_and_extract_takes_bytes_across_the_pair() {
    let zip1 = 0x4e00_3800 | 2 << 16 | 1 << 5;
    let first = bytes([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]);
    let second = bytes([100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115]);
    let (_, result) = run_vector(zip1, first, second);
    assert_eq!(result, bytes([0, 100, 1, 101, 2, 102, 3, 103, 4, 104, 5, 105, 6, 106, 7, 107]));
    let uzp2 = zip1 & !0x7000 | 0x6000;
    let (_, result) = run_vector(uzp2, first, second);
    assert_eq!(result.to_le_bytes()[0], 1);
    let ext = 0x6e00_0000 | 2 << 16 | 5 << 11 | 1 << 5;
    let (_, result) = run_vector(ext, first, second);
    assert_eq!(result, bytes([5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 100, 101, 102, 103, 104]));
    assert_illegal(0x2e00_0000 | 8 << 11 | 2 << 16);
}

#[test]
fn bitwise_select_forms_use_the_destination_as_the_mask_or_the_value() {
    let bsl = 0x6e60_1c00 | 2 << 16 | 1 << 5;
    let (_, result) =
        run_vector(bsl, 0xffff_ffff_ffff_ffff_0000_0000_0000_0000, 0x0f0f_0f0f_0f0f_0f0f_0f0f_0f0f_0f0f_0f0f);
    assert_eq!(
        result,
        (0xffff_ffff_ffff_ffff_0000_0000_0000_0000 & 0xdead_beef_dead_beef_dead_beef_dead_beef)
            | (0x0f0f_0f0f_0f0f_0f0f_0f0f_0f0f_0f0f_0f0f & !0xdead_beef_dead_beef_dead_beef_dead_beef)
    );
}

#[test]
fn multiple_structure_loads_deinterleave_and_write_back_the_base() {
    let mut machine = machine();
    machine.regs.x[3] = BASE;
    let memory: Vec<u8> = (0..32).collect();
    machine.memory.write_bytes(BASE, &memory);
    let ld2_post = multiple(1, 1, 1, 0b1000, 0) | 31 << 16;
    assert_eq!(step(&mut machine, ld2_post), Exit::Next);
    let evens: Vec<u8> = (0..16).map(|index| index * 2).collect();
    let odds: Vec<u8> = (0..16).map(|index| index * 2 + 1).collect();
    assert_eq!(machine.vector(0).to_le_bytes().to_vec(), evens);
    assert_eq!(machine.vector(1).to_le_bytes().to_vec(), odds);
    assert_eq!(machine.regs.x[3], BASE + 32);
}

#[test]
fn a_multiple_register_load_that_faults_changes_no_register_and_no_base() {
    let mut machine = machine();
    machine.regs.x[3] = READ_ONLY_PAGE + PAGE - 24;
    machine.set_vector(0, 7);
    machine.set_vector(1, 8);
    let ld1_four = multiple(1, 1, 1, 0b0010, 3) | 31 << 16;
    assert!(machine.run(ld1_four).is_err());
    assert_eq!(machine.vector(0), 7);
    assert_eq!(machine.vector(1), 8);
    assert_eq!(machine.regs.x[3], READ_ONLY_PAGE + PAGE - 24);
}

#[test]
fn a_structure_store_probes_the_whole_range_before_writing() {
    let mut machine = machine();
    machine.regs.x[3] = READ_ONLY_PAGE - 16;
    machine.set_vector(0, u128::MAX);
    machine.set_vector(1, u128::MAX);
    let st1_two = multiple(1, 0, 0, 0b1010, 0);
    assert!(machine.run(st1_two).is_err());
    assert_eq!(machine.memory.bytes(READ_ONLY_PAGE - 16, 16).unwrap(), [0; 16]);
    machine.regs.x[3] = SECOND_PAGE - 16;
    assert_eq!(step(&mut machine, st1_two), Exit::Next);
    assert_eq!(machine.memory.bytes(SECOND_PAGE - 16, 16).unwrap(), [0xff; 16]);
}

#[test]
fn single_structure_forms_replicate_insert_and_wrap_the_register_list() {
    let mut machine = machine();
    machine.regs.x[3] = BASE;
    machine.memory.write_bytes(BASE, &[0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]);
    machine.set_vector(31, u128::MAX);
    let ld2r_word = single(1, 0, 1, 0b110, (0, 2, 1)) | 31;
    assert_eq!(step(&mut machine, ld2r_word), Exit::Next);
    assert_eq!(machine.vector(31), 0x4433_2211_4433_2211_4433_2211_4433_2211);
    assert_eq!(machine.vector(0), 0x8877_6655_8877_6655_8877_6655_8877_6655);
    let ld1_lane = single(0, 1, 1, 0b000, (0, 3, 0)) | 31 << 16 | 5;
    machine.set_vector(5, 0);
    assert_eq!(step(&mut machine, ld1_lane), Exit::Next);
    assert_eq!(machine.vector(5), 0x11 << 24);
    assert_eq!(machine.regs.x[3], BASE + 1);
}

#[test]
fn reserved_and_later_encodings_raise_illegal() {
    for word in [
        0x0e60_d400,
        0x0ea0_dc00,
        0x0e20_ec00,
        0x5e20_d400,
        0x0e61_a800,
        0x0e21_e800,
        0x0ea1_6800,
        0x2e21_6800,
        0x2e21_7800,
        0x5ea0_f800,
        0x7e21_6800,
        0x0e30_c800,
        0x2e30_c800,
        0x6e70_c800,
        0x5e30_d800,
        0x7eb0_d800,
        0x0f10_e400,
        0x0f40_e400,
        0x0f00_1000,
        0x0f40_1000,
        0x4fe0_1000,
        0x0fc0_1000,
        0x2f80_1000,
        0x7f80_1000,
    ] {
        assert_illegal(word);
    }
}

#[test]
fn polynomial_multiply_long_needs_its_feature_for_the_wide_form() {
    let pmull_1q = 0x0ee0_e000 | 2 << 16 | 1 << 5;
    let mut machine = machine();
    machine.set_vector(1, 3);
    machine.set_vector(2, 3);
    assert_eq!(step(&mut machine, pmull_1q), Exit::Next);
    assert_eq!(machine.vector(0), 5);
    machine.private.isa &= !Feature::Pmull.bit();
    assert_eq!(step(&mut machine, pmull_1q), Exit::Trap);
}

#[test]
fn floating_point_lanes_follow_the_nan_and_flag_rules() {
    let fadd = 0x4e20_d400 | 2 << 16 | 1 << 5;
    let mut machine = machine();
    machine.set_vector(1, 0x7f80_0001_3f80_0000_ff80_0000_7fc0_0042);
    machine.set_vector(2, 0x3f80_0000_3f80_0000_7f80_0000_3f80_0000);
    assert_eq!(step(&mut machine, fadd), Exit::Next);
    let lanes = machine.vector(0).to_le_bytes();
    assert_eq!(u32::from_le_bytes([lanes[0], lanes[1], lanes[2], lanes[3]]), 0x7fc0_0042);
    assert_eq!(u32::from_le_bytes([lanes[4], lanes[5], lanes[6], lanes[7]]), 0x7fc0_0000);
    assert_eq!(u32::from_le_bytes([lanes[8], lanes[9], lanes[10], lanes[11]]), 0x4000_0000);
    assert_eq!(machine.regs.fpsr & 1, 1);
    machine.regs.fpcr = DEFAULT_NAN;
    machine.regs.fpsr = 0;
    assert_eq!(step(&mut machine, fadd), Exit::Next);
    assert_eq!(machine.vector(0) as u32, 0x7fc0_0000);
}

#[test]
fn narrowing_to_odd_rounds_to_odd_and_converts_back_exactly() {
    let fcvtxn = 0x2e61_6800 | 1 << 5;
    let mut machine = machine();
    machine
        .set_vector(1, u128::from(0x3ff0_0000_0000_0001_u64) | u128::from(0x4000_0000_0000_0000_u64) << 64);
    assert_eq!(step(&mut machine, fcvtxn), Exit::Next);
    assert_eq!(machine.vector(0) as u32, 0x3f80_0001);
    machine.regs.fpcr = ROUND_ZERO;
    let fcvtn = 0x0e61_6800 | 1 << 5;
    assert_eq!(step(&mut machine, fcvtn), Exit::Next);
    assert_eq!(machine.vector(0) as u32, 0x3f80_0000);
}

#[test]
fn fixed_point_conversion_scales_by_the_immediate() {
    let scvtf = 0x0f00_e400 | 0b0100_000 << 16 | 1 << 5;
    let mut machine = machine();
    machine.set_vector(1, 3);
    assert_eq!(step(&mut machine, scvtf), Exit::Next);
    assert_eq!(machine.vector(0) as u32, 0x3040_0000);
}
