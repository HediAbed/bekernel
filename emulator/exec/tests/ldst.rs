#![allow(clippy::unwrap_used, clippy::panic)]

use kwemu_exec::testing::Machine;
use kwemu_exec::{ExecError, MemoryFault};
use kwemu_state::{Access, Exit, NO_RESERVATION, TrapKind};

const BASE: u64 = 0x1000;
const PAGE: u64 = 0x1000;
const START: u64 = 0x40_0000;

fn machine() -> Machine {
    let mut machine = Machine::new(BASE);
    machine.memory.map(2, true).unwrap();
    machine.memory.map(1, false).unwrap();
    machine.regs.pc = START;
    machine
}

fn step(machine: &mut Machine, word: u32) -> Exit {
    machine.run(word).unwrap()
}

fn fault(machine: &mut Machine, word: u32) -> MemoryFault {
    match machine.run(word) {
        Err(ExecError::Memory(fault)) => fault,
        other => panic!("expected a fault, got {other:?}"),
    }
}

fn unsigned(size: u32, load: bool, imm: u32, rn: u32, rt: u32) -> u32 {
    (size << 30) | 0x3900_0000 | (u32::from(load) << 22) | (imm << 10) | (rn << 5) | rt
}

fn indexed(size: u32, opc: u32, kind: u32, imm9: u32, rn: u32, rt: u32) -> u32 {
    (size << 30) | 0x3800_0000 | (opc << 22) | ((imm9 & 0x1ff) << 12) | (kind << 10) | (rn << 5) | rt
}

fn register_offset(size: u32, opc: u32, rm: u32, option: u32, scaled: bool, rn: u32, rt: u32) -> u32 {
    (size << 30)
        | 0x3820_0800
        | (opc << 22)
        | (rm << 16)
        | (option << 13)
        | (u32::from(scaled) << 12)
        | (rn << 5)
        | rt
}

fn pair(opc: u32, kind: u32, load: bool, imm7: u32, rt2: u32, rn: u32, rt: u32) -> u32 {
    (opc << 30)
        | 0x2800_0000
        | (kind << 23)
        | (u32::from(load) << 22)
        | ((imm7 & 0x7f) << 15)
        | (rt2 << 10)
        | (rn << 5)
        | rt
}

fn exclusive(size: u32, flags: u32, rs: u32, rt2: u32, rn: u32, rt: u32) -> u32 {
    (size << 30) | 0x0800_0000 | (flags << 21) | (rs << 16) | (rt2 << 10) | (rn << 5) | rt
}

const FLAG_ORDERED: u32 = 0b100;
const FLAG_LOAD: u32 = 0b010;
const FLAG_PAIR: u32 = 0b001;
const RELEASE_ACQUIRE: u32 = 1 << 15;
const NONE: u32 = 31;

fn atomic(size: u32, opcode: u32, swap: bool, rs: u32, rn: u32, rt: u32) -> u32 {
    (size << 30) | 0x3820_0000 | (u32::from(swap) << 15) | (opcode << 12) | (rs << 16) | (rn << 5) | rt
}

fn fill(machine: &mut Machine, address: u64, value: u64) {
    machine.memory.write_bytes(address, &value.to_le_bytes());
}

fn read(machine: &Machine, address: u64) -> u64 {
    u64::from_le_bytes(machine.memory.bytes(address, 8).unwrap().try_into().unwrap())
}

#[test]
fn unsigned_offset_loads_scale_the_immediate_and_zero_extend() {
    let mut machine = machine();
    machine.regs.x[1] = BASE;
    fill(&mut machine, BASE + 16, 0xffff_ffff_8000_00ff);
    step(&mut machine, unsigned(0, true, 16, 1, 2));
    assert_eq!(machine.regs.x[2], 0xff);
    step(&mut machine, unsigned(2, true, 4, 1, 2));
    assert_eq!(machine.regs.x[2], 0x8000_00ff);
    step(&mut machine, unsigned(3, true, 2, 1, 2));
    assert_eq!(machine.regs.x[2], 0xffff_ffff_8000_00ff);
    assert_eq!(machine.regs.pc, START + 12);
}

#[test]
fn signed_loads_extend_to_the_destination_width() {
    let mut machine = machine();
    machine.regs.x[1] = BASE;
    fill(&mut machine, BASE, 0x8001_80ff);
    step(&mut machine, indexed(0, 2, 0, 0, 1, 2));
    assert_eq!(machine.regs.x[2], 0xffff_ffff_ffff_ffff);
    step(&mut machine, indexed(0, 3, 0, 0, 1, 2));
    assert_eq!(machine.regs.x[2], 0xffff_ffff);
    step(&mut machine, indexed(1, 2, 0, 0, 1, 2));
    assert_eq!(machine.regs.x[2], 0xffff_ffff_ffff_80ff);
    step(&mut machine, indexed(1, 3, 0, 0, 1, 2));
    assert_eq!(machine.regs.x[2], 0xffff_80ff);
    step(&mut machine, indexed(2, 2, 0, 0, 1, 2));
    assert_eq!(machine.regs.x[2], 0xffff_ffff_8001_80ff);
}

#[test]
fn writeback_loads_let_the_loaded_value_win_over_the_base() {
    let mut machine = machine();
    machine.regs.x[1] = BASE;
    fill(&mut machine, BASE + 8, 0x77);
    step(&mut machine, indexed(3, 1, 3, 8, 1, 1));
    assert_eq!(machine.regs.x[1], 0x77);
    machine.regs.x[1] = BASE;
    fill(&mut machine, BASE, 0x55);
    step(&mut machine, indexed(3, 1, 1, 8, 1, 2));
    assert_eq!((machine.regs.x[1], machine.regs.x[2]), (BASE + 8, 0x55));
}

#[test]
fn stores_with_writeback_use_the_old_value_and_the_stack_pointer_base() {
    let mut machine = machine();
    machine.regs.sp = BASE + 32;
    machine.regs.x[3] = 0x1122_3344_5566_7788;
    step(&mut machine, indexed(3, 0, 3, 0x1f0, 31, 3));
    assert_eq!(machine.regs.sp, BASE + 16);
    assert_eq!(read(&machine, BASE + 16), 0x1122_3344_5566_7788);
}

#[test]
fn register_offset_requires_a_wide_option_and_applies_the_shift() {
    let mut machine = machine();
    machine.regs.x[2] = 0xffff_ffff_ffff_fffe;
    machine.regs.x[1] = BASE + 16;
    step(&mut machine, register_offset(3, 1, 2, 3, true, 1, 4));
    assert_eq!(machine.regs.x[4], read(&machine, BASE));
    let reserved_option = register_offset(3, 1, 2, 0, false, 1, 4);
    assert_eq!(step(&mut machine, reserved_option), Exit::Trap);
    assert_eq!(machine.hart.trap_kind(), Some(TrapKind::Illegal));
}

#[test]
fn prefetch_has_no_effect_and_rejects_writeback() {
    let mut machine = machine();
    let before = machine.regs;
    machine.regs.x[1] = 0;
    assert_eq!(step(&mut machine, unsigned(3, false, 0, 1, 0) | (2 << 22)), Exit::Next);
    assert_eq!(machine.memory.stores, 0);
    assert_eq!(step(&mut machine, indexed(3, 2, 3, 0, 1, 0)), Exit::Trap);
    assert_eq!(machine.hart.trap_kind(), Some(TrapKind::Illegal));
    assert_eq!(machine.regs.x[2], before.x[2]);
}

#[test]
fn literal_loads_are_relative_to_the_pc() {
    let mut machine = machine();
    machine.regs.pc = BASE + 8;
    fill(&mut machine, BASE, 0xffff_fff0_8000_0001);
    let ldrsw = 0x9800_0000 | ((0x7_fffe_u32) << 5) | 3;
    assert_eq!(step(&mut machine, ldrsw), Exit::Next);
    assert_eq!(machine.regs.x[3], 0xffff_ffff_8000_0001);
    machine.regs.pc = BASE + 8;
    let reserved = 0xdc00_0000 | ((0x7_fffe_u32) << 5) | 4;
    assert_eq!(step(&mut machine, reserved), Exit::Trap);
    let ldr_q = 0x9c00_0000 | ((0x7_fffe_u32) << 5) | 4;
    assert_eq!(step(&mut machine, ldr_q), Exit::Next);
    assert_eq!(
        machine.vector(4),
        u128::from(read(&machine, BASE)) | (u128::from(read(&machine, BASE + 8)) << 64)
    );
}

#[test]
fn pair_pre_index_store_pushes_and_updates_the_stack_pointer() {
    let mut machine = machine();
    machine.regs.sp = BASE + 64;
    machine.regs.x[0] = 0xa;
    machine.regs.x[1] = 0xb;
    step(&mut machine, 0xa9bf_07e0);
    assert_eq!(machine.regs.sp, BASE + 48);
    assert_eq!((read(&machine, BASE + 48), read(&machine, BASE + 56)), (0xa, 0xb));
}

#[test]
fn pair_post_index_load_reads_before_moving_the_base() {
    let mut machine = machine();
    machine.regs.x[2] = BASE;
    fill(&mut machine, BASE, 5);
    fill(&mut machine, BASE + 8, 6);
    step(&mut machine, pair(2, 1, true, 2, 4, 2, 3));
    assert_eq!((machine.regs.x[3], machine.regs.x[4], machine.regs.x[2]), (5, 6, BASE + 16));
}

#[test]
fn pair_stores_that_straddle_into_a_read_only_page_write_nothing() {
    let mut machine = machine();
    let edge = BASE + 2 * PAGE - 8;
    machine.regs.x[2] = edge;
    machine.regs.x[3] = 1;
    machine.regs.x[4] = 2;
    let faulting = fault(&mut machine, pair(2, 2, false, 0, 4, 2, 3));
    assert_eq!(faulting, MemoryFault { address: edge + 8 + 7, access: Access::Write });
    assert_eq!(machine.memory.stores, 0);
    assert_eq!(read(&machine, edge), 0);
    assert_eq!(machine.regs.x[2], edge);
}

#[test]
fn pair_loads_that_fault_on_the_second_half_change_no_register() {
    let mut machine = machine();
    let edge = BASE + 3 * PAGE - 8;
    machine.regs.x[2] = edge;
    machine.regs.x[3] = 9;
    fill(&mut machine, edge, 0x44);
    let faulting = fault(&mut machine, pair(2, 3, true, 0, 4, 2, 3));
    assert_eq!(faulting.address, edge + 8);
    assert_eq!((machine.regs.x[2], machine.regs.x[3]), (edge, 9));
}

#[test]
fn signed_word_pair_extends_both_and_rejects_stores() {
    let mut machine = machine();
    machine.regs.x[2] = BASE;
    fill(&mut machine, BASE, 0x7fff_ffff_8000_0000);
    step(&mut machine, pair(1, 2, true, 0, 4, 2, 3));
    assert_eq!((machine.regs.x[3], machine.regs.x[4]), (0xffff_ffff_8000_0000, 0x7fff_ffff));
    assert_eq!(step(&mut machine, pair(1, 2, false, 0, 4, 2, 3)), Exit::Trap);
    assert_eq!(step(&mut machine, pair(1, 0, true, 0, 4, 2, 3)), Exit::Trap);
    assert_eq!(step(&mut machine, pair(3, 2, true, 0, 4, 2, 3)), Exit::Trap);
}

#[test]
fn quad_store_checks_both_pages_before_writing() {
    let mut machine = machine();
    machine.regs.x[1] = BASE + 2 * PAGE - 8;
    machine.set_vector(5, u128::MAX);
    let store_q = 0x3d80_0000 | (1 << 5) | 5;
    let faulting = fault(&mut machine, store_q);
    assert_eq!(faulting.access, Access::Write);
    assert_eq!(machine.memory.stores, 0);
}

#[test]
fn exclusive_pair_of_loads_and_stores_follows_the_monitor() {
    let mut machine = machine();
    machine.regs.x[1] = BASE;
    machine.regs.x[2] = 0x1234;
    fill(&mut machine, BASE, 0x55);
    let ldxr = exclusive(3, FLAG_LOAD, NONE, NONE, 1, 3);
    let stxr = exclusive(3, 0, 4, NONE, 1, 2);
    step(&mut machine, ldxr);
    assert_eq!(machine.regs.x[3], 0x55);
    assert_eq!((machine.hart.reservation, machine.private.exclusive_size), (BASE, 8));
    step(&mut machine, stxr);
    assert_eq!(machine.regs.x[4], 0);
    assert_eq!(read(&machine, BASE), 0x1234);
    assert_eq!(machine.hart.reservation, NO_RESERVATION);
    machine.regs.x[4] = 9;
    step(&mut machine, stxr);
    assert_eq!(machine.regs.x[4], 1);
}

#[test]
fn store_exclusive_fails_for_another_address_or_size_and_still_closes_the_monitor() {
    let mut machine = machine();
    machine.regs.x[1] = BASE;
    step(&mut machine, exclusive(3, FLAG_LOAD, NONE, NONE, 1, 3));
    machine.regs.x[1] = BASE + 8;
    machine.regs.x[2] = 7;
    step(&mut machine, exclusive(3, 0, 4, NONE, 1, 2));
    assert_eq!((machine.regs.x[4], read(&machine, BASE + 8)), (1, 0));
    assert_eq!(machine.hart.reservation, NO_RESERVATION);
    machine.regs.x[1] = BASE;
    step(&mut machine, exclusive(3, FLAG_LOAD, NONE, NONE, 1, 3));
    step(&mut machine, exclusive(2, 0, 4, NONE, 1, 2));
    assert_eq!(machine.regs.x[4], 1);
}

#[test]
fn a_faulting_store_exclusive_leaves_the_monitor_open() {
    let mut machine = machine();
    let readonly = BASE + 2 * PAGE;
    machine.regs.x[1] = readonly;
    step(&mut machine, exclusive(3, FLAG_LOAD, NONE, NONE, 1, 3));
    fault(&mut machine, exclusive(3, 0, 4, NONE, 1, 2));
    assert_eq!(machine.hart.reservation, readonly);
}

#[test]
fn misaligned_exclusives_trap_with_the_address_before_anything_else() {
    let mut machine = machine();
    machine.regs.x[1] = BASE + 4;
    machine.hart.reservation = 5;
    assert_eq!(step(&mut machine, exclusive(3, FLAG_LOAD, NONE, NONE, 1, 3)), Exit::Trap);
    assert_eq!(machine.hart.trap_kind(), Some(TrapKind::Misaligned));
    assert_eq!(machine.hart.trap_value, BASE + 4);
    assert_eq!(machine.hart.reservation, 5);
    let ldxp = exclusive(3, FLAG_LOAD | FLAG_PAIR, NONE, 4, 1, 3);
    machine.regs.x[1] = BASE + 8;
    assert_eq!(step(&mut machine, ldxp), Exit::Trap);
    assert_eq!(machine.hart.trap_value, BASE + 8);
}

#[test]
fn exclusive_pair_keeps_both_registers_in_the_monitor() {
    let mut machine = machine();
    machine.regs.x[1] = BASE;
    fill(&mut machine, BASE, 0x1111_2222_3333_4444);
    fill(&mut machine, BASE + 8, 0x5555);
    step(&mut machine, exclusive(3, FLAG_LOAD | FLAG_PAIR, NONE, 4, 1, 3));
    assert_eq!((machine.regs.x[3], machine.regs.x[4]), (0x1111_2222_3333_4444, 0x5555));
    assert_eq!(
        (machine.hart.reservation_value, machine.private.exclusive_second),
        (0x1111_2222_3333_4444, 0x5555)
    );
    machine.regs.x[3] = 1;
    machine.regs.x[4] = 2;
    step(&mut machine, exclusive(3, FLAG_PAIR, 5, 4, 1, 3));
    assert_eq!(machine.regs.x[5], 0);
    assert_eq!((read(&machine, BASE), read(&machine, BASE + 8)), (1, 2));
    step(&mut machine, exclusive(2, FLAG_LOAD | FLAG_PAIR, NONE, 4, 1, 3));
    assert_eq!((machine.regs.x[3], machine.regs.x[4]), (1, 0));
    assert_eq!(machine.private.exclusive_size, 8);
}

#[test]
fn reserved_exclusive_encodings_are_illegal() {
    let mut machine = machine();
    machine.regs.x[1] = BASE;
    let words = [
        exclusive(3, FLAG_LOAD, 1, NONE, 1, 3),
        exclusive(3, FLAG_LOAD, NONE, 1, 1, 3),
        exclusive(3, FLAG_ORDERED | FLAG_LOAD, NONE, NONE, 1, 3),
        exclusive(3, FLAG_ORDERED | FLAG_LOAD, 1, NONE, 1, 3) | RELEASE_ACQUIRE,
        exclusive(0, FLAG_LOAD | FLAG_PAIR, NONE, 4, 1, 3) | RELEASE_ACQUIRE,
    ];
    for word in words {
        machine.hart.trap = 0;
        assert_eq!(step(&mut machine, word), Exit::Trap, "{word:08x}");
        assert_eq!(machine.hart.trap_kind(), Some(TrapKind::Illegal), "{word:08x}");
    }
}

#[test]
fn acquire_and_release_access_aligned_memory_without_the_monitor() {
    let mut machine = machine();
    machine.regs.x[1] = BASE;
    machine.regs.x[2] = 0xabcd_ef01;
    step(&mut machine, exclusive(2, FLAG_ORDERED, NONE, NONE, 1, 2) | RELEASE_ACQUIRE);
    step(&mut machine, exclusive(2, FLAG_ORDERED | FLAG_LOAD, NONE, NONE, 1, 3) | RELEASE_ACQUIRE);
    assert_eq!(machine.regs.x[3], 0xabcd_ef01);
    assert_eq!(machine.hart.reservation, NO_RESERVATION);
}

#[test]
fn atomic_operations_return_the_old_value_and_discard_it_for_the_zero_register() {
    let mut machine = machine();
    machine.regs.x[1] = BASE;
    machine.regs.x[2] = 5;
    fill(&mut machine, BASE, 0xffff_fffe);
    step(&mut machine, atomic(2, 0, false, 2, 1, 3));
    assert_eq!(machine.regs.x[3], 0xffff_fffe);
    assert_eq!(read(&machine, BASE), 3);
    step(&mut machine, atomic(2, 3, false, 2, 1, 31));
    assert_eq!(read(&machine, BASE), 7);
    step(&mut machine, atomic(3, 0, true, 2, 1, 4));
    assert_eq!((machine.regs.x[4], read(&machine, BASE)), (7, 5));
}

#[test]
fn signed_and_unsigned_extrema_compare_at_the_access_width() {
    let mut machine = machine();
    machine.regs.x[1] = BASE;
    machine.regs.x[2] = 0x7f;
    fill(&mut machine, BASE, 0x80);
    step(&mut machine, atomic(0, 4, false, 2, 1, 3));
    assert_eq!(read(&machine, BASE), 0x7f);
    fill(&mut machine, BASE, 0x80);
    step(&mut machine, atomic(0, 6, false, 2, 1, 3));
    assert_eq!(read(&machine, BASE), 0x80);
    step(&mut machine, atomic(0, 5, false, 2, 1, 3));
    assert_eq!(read(&machine, BASE), 0x80);
}

#[test]
fn atomics_are_illegal_without_lse_and_in_the_reserved_space() {
    let mut machine = machine();
    machine.regs.x[1] = BASE;
    machine.private.isa = 0;
    assert_eq!(step(&mut machine, atomic(3, 0, false, 2, 1, 3)), Exit::Trap);
    assert_eq!(machine.hart.trap_kind(), Some(TrapKind::Illegal));
    machine.private.isa = kwemu_state::isa::IMPLEMENTED;
    machine.hart.trap = 0;
    assert_eq!(step(&mut machine, atomic(3, 1, true, 2, 1, 3)), Exit::Trap);
    assert_eq!(machine.hart.trap_kind(), Some(TrapKind::Illegal));
}

#[test]
fn atomic_operations_trap_on_misalignment_and_fault_on_read_only_pages_without_effects() {
    let mut machine = machine();
    machine.regs.x[1] = BASE + 2;
    assert_eq!(step(&mut machine, atomic(2, 0, false, 2, 1, 3)), Exit::Trap);
    assert_eq!(machine.hart.trap_kind(), Some(TrapKind::Misaligned));
    machine.regs.x[1] = BASE + 2 * PAGE;
    machine.regs.x[3] = 99;
    let faulting = fault(&mut machine, atomic(3, 0, false, 2, 1, 3));
    assert_eq!(faulting.access, Access::Write);
    assert_eq!(machine.regs.x[3], 99);
}

#[test]
fn compare_and_swap_returns_the_old_value_in_rs_whether_or_not_it_swaps() {
    let mut machine = machine();
    machine.regs.x[1] = BASE;
    fill(&mut machine, BASE, 0x1_0000_0042);
    machine.regs.x[2] = 0x42;
    machine.regs.x[3] = 0x99;
    let cas_word = 0x88a0_7c00 | (2 << 16) | (1 << 5) | 3;
    step(&mut machine, cas_word);
    assert_eq!(machine.regs.x[2], 0x42);
    assert_eq!(read(&machine, BASE), 0x1_0000_0099);
    machine.regs.x[2] = 0x1;
    step(&mut machine, cas_word);
    assert_eq!(machine.regs.x[2], 0x99);
    assert_eq!(read(&machine, BASE), 0x1_0000_0099);
}

#[test]
fn compare_and_swap_pair_uses_consecutive_even_registers() {
    let mut machine = machine();
    machine.regs.x[1] = BASE;
    fill(&mut machine, BASE, 10);
    fill(&mut machine, BASE + 8, 20);
    machine.regs.x[2] = 10;
    machine.regs.x[3] = 20;
    machine.regs.x[4] = 30;
    machine.regs.x[5] = 40;
    let casp = 0x4820_7c00 | (2 << 16) | (1 << 5) | 4;
    step(&mut machine, casp);
    assert_eq!((read(&machine, BASE), read(&machine, BASE + 8)), (30, 40));
    assert_eq!((machine.regs.x[2], machine.regs.x[3]), (10, 20));
    let odd = 0x4820_7c00 | (3 << 16) | (1 << 5) | 4;
    assert_eq!(step(&mut machine, odd), Exit::Trap);
    machine.regs.x[1] = BASE + 8;
    assert_eq!(step(&mut machine, casp), Exit::Trap);
    assert_eq!(machine.hart.trap_kind(), Some(TrapKind::Misaligned));
}

#[test]
fn word_pair_compare_and_swap_packs_both_registers_into_one_double_word() {
    let mut machine = machine();
    machine.regs.x[1] = BASE;
    fill(&mut machine, BASE, 0x2222_2222_1111_1111);
    machine.regs.x[2] = 0xffff_1111_1111;
    machine.regs.x[3] = 0x2222_2222;
    machine.regs.x[4] = 0xa;
    machine.regs.x[5] = 0xb;
    let casp = 0x0820_7c00 | (2 << 16) | (1 << 5) | 4;
    step(&mut machine, casp);
    assert_eq!(read(&machine, BASE), 0x0000_000b_0000_000a);
    assert_eq!((machine.regs.x[2], machine.regs.x[3]), (0x1111_1111, 0x2222_2222));
}
