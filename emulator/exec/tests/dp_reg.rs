#![allow(clippy::unwrap_used)]

use kwemu_exec::testing::Machine;
use kwemu_state::{Exit, Feature, TrapKind};

const START: u64 = 0x4000;

fn machine() -> Machine {
    let mut machine = Machine::new(0);
    machine.regs.pc = START;
    machine
}

fn step(machine: &mut Machine, word: u32) -> Exit {
    machine.run(word).unwrap()
}

#[test]
fn shifted_register_add_shifts_the_second_operand() {
    let mut machine = machine();
    machine.regs.x[1] = 1;
    machine.regs.x[2] = 3;
    step(&mut machine, 0x8b02_0c20);
    assert_eq!(machine.regs.x[0], 25);
}

#[test]
fn narrow_flag_setting_add_sees_32_bit_overflow() {
    let mut machine = machine();
    machine.regs.x[1] = 0x7fff_ffff;
    machine.regs.x[2] = 1;
    step(&mut machine, 0x2b02_0020);
    assert_eq!(machine.regs.x[0], 0x8000_0000);
    assert_eq!(machine.regs.nzcv, 0x9000_0000);
}

#[test]
fn extended_register_add_reads_the_stack_pointer() {
    let mut machine = machine();
    machine.regs.sp = 0x100;
    machine.regs.x[2] = 0xffff_ffff_0000_0003;
    step(&mut machine, 0x8b22_4be0);
    assert_eq!(machine.regs.x[0], 0x10c);
}

#[test]
fn logical_register_forms_and_inversion() {
    let mut machine = machine();
    machine.regs.x[1] = 0xff00;
    machine.regs.x[2] = 0x0ff0;
    step(&mut machine, 0x8a02_0020);
    assert_eq!(machine.regs.x[0], 0x0f00);
    step(&mut machine, 0x0a22_0020);
    assert_eq!(machine.regs.x[0], 0xf000);
}

#[test]
fn add_with_carry_uses_the_carry_flag() {
    let mut machine = machine();
    machine.regs.x[1] = 1;
    machine.regs.x[2] = 2;
    machine.regs.nzcv = 0x2000_0000;
    step(&mut machine, 0x9a02_0020);
    assert_eq!(machine.regs.x[0], 4);
}

#[test]
fn conditional_compare_sets_the_given_flags_when_the_condition_fails() {
    let mut machine = machine();
    machine.regs.x[1] = 3;
    machine.regs.nzcv = 0;
    step(&mut machine, 0xfa43_0824);
    assert_eq!(machine.regs.nzcv, 0x4000_0000);
    machine.regs.nzcv = 0x4000_0000;
    step(&mut machine, 0xfa43_0824);
    assert_eq!(machine.regs.nzcv, 0x6000_0000);
}

#[test]
fn conditional_select_and_increment() {
    let mut machine = machine();
    machine.regs.x[1] = 10;
    machine.regs.x[2] = 20;
    machine.regs.nzcv = 0x4000_0000;
    step(&mut machine, 0x9a82_1020);
    assert_eq!(machine.regs.x[0], 20);
    step(&mut machine, 0x9a82_1420);
    assert_eq!(machine.regs.x[0], 21);
}

#[test]
fn one_source_bit_and_byte_operations() {
    let mut machine = machine();
    machine.regs.x[1] = 0x0102_0304_0506_0708;
    step(&mut machine, 0xdac0_0c20);
    assert_eq!(machine.regs.x[0], 0x0807_0605_0403_0201);
    step(&mut machine, 0xdac0_0020);
    assert_eq!(machine.regs.x[0], 0x10e0_60a0_20c0_4080);
    machine.regs.x[1] = 0x0000_0000_00ff_0000;
    step(&mut machine, 0x5ac0_1020);
    assert_eq!(machine.regs.x[0], 8);
    machine.regs.x[1] = u64::MAX;
    step(&mut machine, 0xdac0_1420);
    assert_eq!(machine.regs.x[0], 63);
}

#[test]
fn division_and_variable_shift() {
    let mut machine = machine();
    machine.regs.x[1] = 100;
    machine.regs.x[2] = 7;
    step(&mut machine, 0x9ac2_0820);
    assert_eq!(machine.regs.x[0], 14);
    machine.regs.x[1] = (-100_i64).cast_unsigned();
    step(&mut machine, 0x9ac2_0c20);
    assert_eq!(machine.regs.x[0], (-14_i64).cast_unsigned());
    machine.regs.x[1] = 0x8000;
    machine.regs.x[2] = 67;
    step(&mut machine, 0x9ac2_2420);
    assert_eq!(machine.regs.x[0], 0x1000);
}

#[test]
fn crc32_needs_the_feature() {
    let mut machine = machine();
    machine.regs.x[1] = 0;
    machine.regs.x[2] = 0x61;
    let crc32b_w0_w1_w2 = 0x1ac2_4020;
    step(&mut machine, crc32b_w0_w1_w2);
    assert_eq!(machine.regs.x[0], 0x3ab5_51ce);
    machine.private.isa = Feature::Aes.bit();
    assert_eq!(step(&mut machine, crc32b_w0_w1_w2), Exit::Trap);
    assert_eq!(machine.hart.trap_kind(), Some(TrapKind::Illegal));
}

#[test]
fn three_source_multiplies() {
    let mut machine = machine();
    machine.regs.x[1] = 6;
    machine.regs.x[2] = 7;
    machine.regs.x[3] = 100;
    step(&mut machine, 0x9b02_0c20);
    assert_eq!(machine.regs.x[0], 142);
    step(&mut machine, 0x9b02_8c20);
    assert_eq!(machine.regs.x[0], 58);
    machine.regs.x[1] = u64::MAX;
    machine.regs.x[2] = 2;
    step(&mut machine, 0x9b42_7c20);
    assert_eq!(machine.regs.x[0], u64::MAX);
    step(&mut machine, 0x9bc2_7c20);
    assert_eq!(machine.regs.x[0], 1);
}

#[test]
fn reserved_encodings_are_illegal_and_leave_the_state_alone() {
    let mut machine = machine();
    machine.regs.x[0] = 99;
    let shifted_add_with_reserved_type = 0x8bc2_0c20;
    assert_eq!(step(&mut machine, shifted_add_with_reserved_type), Exit::Trap);
    assert_eq!(machine.regs.x[0], 99);
    assert_eq!(machine.regs.pc, START);
}
