#![allow(clippy::unwrap_used)]

use kwemu_exec::testing::Machine;
use kwemu_state::{Exit, TrapKind};

const START: u64 = 0x12_3456;

fn machine() -> Machine {
    let mut machine = Machine::new(0);
    machine.regs.pc = START;
    machine
}

fn step(machine: &mut Machine, word: u32) -> Exit {
    machine.run(word).unwrap()
}

#[test]
fn add_immediate_retires_and_advances_the_pc() {
    let mut machine = machine();
    machine.regs.x[1] = 5;
    assert_eq!(step(&mut machine, 0x9100_0420), Exit::Next);
    assert_eq!((machine.regs.x[0], machine.regs.pc), (6, START + 4));
}

#[test]
fn add_immediate_to_the_stack_pointer_writes_the_stack_pointer() {
    let mut machine = machine();
    machine.regs.sp = 0x1000;
    let add_sp_sp_16 = 0x9100_43ff;
    step(&mut machine, add_sp_sp_16);
    assert_eq!(machine.regs.sp, 0x1010);
}

#[test]
fn cmp_immediate_writes_flags_and_not_the_zero_register() {
    let mut machine = machine();
    machine.regs.x[1] = 3;
    let cmp_x1_3 = 0xf100_0c3f;
    step(&mut machine, cmp_x1_3);
    assert_eq!(machine.regs.nzcv, 0x6000_0000);
    assert_eq!(machine.regs.sp, 0);
}

#[test]
fn adrp_clears_the_page_offset_of_the_pc() {
    let mut machine = machine();
    step(&mut machine, 0x9000_0001);
    assert_eq!(machine.regs.x[1], START & !0xfff);
}

#[test]
fn adr_reaches_backwards() {
    let mut machine = machine();
    let adr_x1_minus_4 = 0x10ff_ffe1;
    step(&mut machine, adr_x1_minus_4);
    assert_eq!(machine.regs.x[1], START - 4);
}

#[test]
fn move_wide_keeps_and_replaces_the_right_halfwords() {
    let mut machine = machine();
    step(&mut machine, 0xd2a2_4680);
    assert_eq!(machine.regs.x[0], 0x1234_0000);
    step(&mut machine, 0xf29f_ffe0);
    assert_eq!(machine.regs.x[0], 0x1234_ffff);
    step(&mut machine, 0x1280_0000);
    assert_eq!(machine.regs.x[0], 0xffff_ffff);
}

#[test]
fn move_wide_narrow_with_a_high_halfword_is_illegal() {
    let mut machine = machine();
    assert_eq!(step(&mut machine, 0x52c0_0000), Exit::Trap);
    assert_eq!(machine.hart.trap_kind(), Some(TrapKind::Illegal));
    assert_eq!(machine.hart.trap_value, 0x52c0_0000);
    assert_eq!(machine.regs.pc, START);
}

#[test]
fn bitfield_aliases_shift_and_extend() {
    let mut machine = machine();
    machine.regs.x[1] = 0x8000_0001;
    step(&mut machine, 0xd37c_ec20);
    assert_eq!(machine.regs.x[0], 0x8_0000_0010);
    step(&mut machine, 0x9340_7c20);
    assert_eq!(machine.regs.x[0], 0xffff_ffff_8000_0001);
}

#[test]
fn extract_takes_bits_from_the_register_pair() {
    let mut machine = machine();
    machine.regs.x[1] = 0xabcd;
    machine.regs.x[2] = 0x1234_5678_0000_0100;
    step(&mut machine, 0x93c2_2020);
    assert_eq!(machine.regs.x[0], 0xcd12_3456_7800_0001);
}

#[test]
fn logical_immediate_applies_the_decoded_mask() {
    let mut machine = machine();
    machine.regs.x[1] = 0x1234;
    step(&mut machine, 0x9240_1c20);
    assert_eq!(machine.regs.x[0], 0x34);
}

#[test]
fn logical_immediate_with_an_unencodable_mask_is_illegal() {
    let mut machine = machine();
    let all_ones_immediate = 0x9240_fc20;
    assert_eq!(step(&mut machine, all_ones_immediate), Exit::Trap);
    assert_eq!(machine.hart.trap_kind(), Some(TrapKind::Illegal));
}

#[test]
fn tag_arithmetic_is_illegal() {
    let mut machine = machine();
    assert_eq!(step(&mut machine, 0x9180_0000), Exit::Trap);
}
