#![allow(clippy::unwrap_used)]

use kwemu_exec::families::branch::finish_counter;
use kwemu_exec::testing::Machine;
use kwemu_state::{Access, Exit, Feature, NO_RESERVATION, TrapKind};

const START: u64 = 0x4000;
const WINDOW: u64 = 0x10_0000;
const PAGE: u64 = 4096;
const PAGE_LENGTH: usize = 4096;

fn machine() -> Machine {
    let mut machine = Machine::new(WINDOW);
    machine.regs.pc = START;
    machine.memory.map(1, true).unwrap();
    machine.memory.map(1, false).unwrap();
    machine
}

fn step(machine: &mut Machine, word: u32) -> Exit {
    machine.run(word).unwrap()
}

#[test]
fn direct_branches_jump_and_link() {
    let mut machine = machine();
    assert_eq!(step(&mut machine, 0x1400_0002), Exit::Jump);
    assert_eq!(machine.regs.pc, START + 8);
    machine.regs.pc = START;
    step(&mut machine, 0x9400_0002);
    assert_eq!((machine.regs.pc, machine.regs.x[30]), (START + 8, START + 4));
}

#[test]
fn compare_and_test_branches_fall_through_when_not_taken() {
    let mut machine = machine();
    machine.regs.x[0] = 1;
    assert_eq!(step(&mut machine, 0xb400_0040), Exit::Next);
    assert_eq!(machine.regs.pc, START + 4);
    machine.regs.pc = START;
    assert_eq!(step(&mut machine, 0xb500_0040), Exit::Jump);
    machine.regs.pc = START;
    machine.regs.x[0] = 8;
    assert_eq!(step(&mut machine, 0x3718_0040), Exit::Jump);
    machine.regs.pc = START;
    assert_eq!(step(&mut machine, 0x3618_0040), Exit::Next);
}

#[test]
fn conditional_branch_follows_the_flags() {
    let mut machine = machine();
    machine.regs.nzcv = 0x4000_0000;
    assert_eq!(step(&mut machine, 0x5400_0040), Exit::Jump);
    machine.regs.pc = START;
    assert_eq!(step(&mut machine, 0x5400_0041), Exit::Next);
}

#[test]
fn register_branches_read_the_target_before_linking() {
    let mut machine = machine();
    machine.regs.x[30] = 0x9000;
    let blr_x30 = 0xd63f_03c0;
    assert_eq!(step(&mut machine, blr_x30), Exit::Jump);
    assert_eq!((machine.regs.pc, machine.regs.x[30]), (0x9000, START + 4));
    let ret = 0xd65f_03c0;
    step(&mut machine, ret);
    assert_eq!(machine.regs.pc, START + 4);
}

#[test]
fn exceptions_trap_without_retiring() {
    let mut machine = machine();
    assert_eq!(step(&mut machine, 0xd400_0001), Exit::Trap);
    assert_eq!(machine.hart.trap_kind(), Some(TrapKind::Syscall));
    assert_eq!(machine.regs.pc, START);
    assert_eq!(step(&mut machine, 0xd420_0020), Exit::Trap);
    assert_eq!(machine.hart.trap_kind(), Some(TrapKind::Breakpoint));
    assert_eq!(machine.hart.trap_value, 0xd420_0020);
    assert_eq!(step(&mut machine, 0xd440_0000), Exit::Trap);
    assert_eq!(machine.hart.trap_kind(), Some(TrapKind::Illegal));
}

#[test]
fn hints_and_barriers_retire_and_clrex_drops_the_reservation() {
    let mut machine = machine();
    machine.hart.reservation = 0x1234;
    assert_eq!(step(&mut machine, 0xd503_201f), Exit::Next);
    assert_eq!(machine.hart.reservation, 0x1234);
    step(&mut machine, 0xd503_3bbf);
    step(&mut machine, 0xd503_305f);
    assert_eq!(machine.hart.reservation, NO_RESERVATION);
}

#[test]
fn reads_and_writes_the_user_system_registers() {
    let mut machine = machine();
    machine.regs.x[0] = u64::MAX;
    step(&mut machine, 0xd51b_4200);
    assert_eq!(machine.regs.nzcv, 0xf000_0000);
    step(&mut machine, 0xd53b_4201);
    assert_eq!(machine.regs.x[1], 0xf000_0000);
    step(&mut machine, 0xd51b_4400);
    assert_eq!(machine.regs.fpcr, 0x0700_0000 | 0x00c0_0000);
    step(&mut machine, 0xd538_0002);
    assert_eq!(machine.regs.x[2], 0x000f_0000);
}

#[test]
fn id_register_follows_the_enabled_features() {
    let mut machine = machine();
    let mrs_isar0 = 0xd538_0600;
    step(&mut machine, mrs_isar0);
    assert_eq!(machine.regs.x[0], 0x1_0021_2120);
    machine.private.isa = Feature::Crc32.bit();
    step(&mut machine, mrs_isar0);
    assert_eq!(machine.regs.x[0], 1 << 16);
}

#[test]
fn counter_read_traps_for_the_run_loop_to_finish() {
    let mut machine = machine();
    assert_eq!(step(&mut machine, 0xd53b_e045), Exit::Trap);
    assert_eq!(machine.hart.trap_kind(), Some(TrapKind::Counter));
    finish_counter(&mut machine.regs, &machine.hart, 77);
    assert_eq!((machine.regs.x[5], machine.regs.pc), (77, START + 4));
}

#[test]
fn zero_block_clears_the_aligned_64_bytes_only() {
    let mut machine = machine();
    machine.memory.fill(WINDOW, 0xaa, PAGE_LENGTH);
    machine.regs.x[0] = WINDOW + 0x47;
    let dc_zva_x0 = 0xd50b_7420;
    step(&mut machine, dc_zva_x0);
    let bytes = machine.memory.bytes(WINDOW, PAGE_LENGTH).unwrap();
    assert!(bytes[0x40..0x80].iter().all(|byte| *byte == 0));
    assert!(bytes[..0x40].iter().chain(&bytes[0x80..]).all(|byte| *byte == 0xaa));
    assert_eq!(machine.memory.stores, 8);
}

#[test]
fn zero_block_in_read_only_memory_faults_before_writing() {
    let mut machine = machine();
    machine.regs.x[0] = WINDOW + PAGE;
    let error = machine.run(0xd50b_7420).unwrap_err();
    assert_eq!(
        error,
        kwemu_exec::ExecError::Memory(kwemu_exec::MemoryFault {
            address: WINDOW + PAGE,
            access: Access::Write
        })
    );
    assert_eq!(machine.memory.stores, 0);
    assert_eq!(machine.regs.pc, START);
}

#[test]
fn clean_probes_read_access_and_invalidate_reports_the_address() {
    let mut machine = machine();
    machine.regs.x[0] = WINDOW + PAGE + 8;
    let dc_cvac_x0 = 0xd50b_7a20;
    assert_eq!(step(&mut machine, dc_cvac_x0), Exit::Next);
    assert_eq!(machine.memory.last_probe, Some((WINDOW + PAGE + 8, Access::Read)));
    machine.regs.x[0] = 0xdead_0000;
    step(&mut machine, 0xd50b_7520);
    assert_eq!(machine.memory.last_invalidation, Some(0xdead_0000));
}

#[test]
fn unallocated_space_is_illegal() {
    let mut machine = machine();
    assert_eq!(step(&mut machine, 0), Exit::Trap);
    assert_eq!(machine.hart.trap_kind(), Some(TrapKind::Illegal));
}
