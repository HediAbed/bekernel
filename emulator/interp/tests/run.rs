#![allow(clippy::unwrap_used)]

mod support;

use kwemu_interp::Guest;
use kwemu_interp::events::StopTier;
use kwemu_interp::run;
use kwemu_mmu::types::BLOCK_WAYS;
use kwemu_mmu::{Cpu, Event, NoJit};
use kwemu_state::{Registers, TrapKind};
use support::*;

const CODE: u64 = BASE;
const SECOND_BLOCK: u64 = BASE + 0x40;
const DOORBELL: u64 = BASE + 0x1800;
const UNMAPPED: u64 = BASE + 4 * PAGE;
const FAULT_ADDRESS: u64 = 0xdead_0000;
const NOP: u32 = 0xd503_201f;
const BR_X1: u32 = 0xd61f_0020;
const BR_X2: u32 = 0xd61f_0040;
const SUB_X0_1: u32 = 0xd100_0400;
const CBNZ_X0_BACK_TWO: u32 = 0xb5ff_ffc0;
const CBZ_X0_FORWARD_FOUR: u32 = 0xb400_0080;
const B_FORWARD_TWO: u32 = 0x1400_0002;
const LDR_X1_X2: u32 = 0xf940_0041;
const STR_X1_X2: u32 = 0xf900_0041;
const STR_W1_X20: u32 = 0xb900_0281;
const SVC: u32 = 0xd400_0001;
const BRK_0X123: u32 = 0xd420_2460;
const MRS_X0_CNTVCT: u32 = 0xd53b_e040;
const SEED_ICOUNT: u64 = 1000;
const INSTRUCTION: u64 = 4;
const SECOND_PAGE: u64 = BASE + PAGE;

struct Machine {
    cpu: Box<Cpu>,
    guest: TestGuest,
    regs: Registers,
}

impl Machine {
    fn new(words: &[u32]) -> Self {
        let mut guest = TestGuest::new();
        guest.load_code(CODE, words);
        let mut regs = Registers::ZERO;
        regs.pc = CODE;
        Self { cpu: run_cpu(), guest, regs }
    }

    fn run(&mut self, budget: u64) -> u32 {
        self.cpu.head.budget = budget;
        run(&mut self.guest, &mut NoJit, &mut self.cpu, &mut self.regs)
    }

    fn event(&self) -> Event {
        self.cpu.head.ev
    }
}

fn kind(trap: TrapKind) -> u32 {
    trap as u32
}

#[test]
fn a_block_that_exactly_fits_the_budget_runs_and_the_next_turn_reports_the_budget() {
    let mut machine = Machine::new(&[NOP, NOP, NOP, BR_X1]);
    machine.regs.x[1] = SECOND_BLOCK;
    assert_eq!(machine.run(4), kind(TrapKind::Budget));
    assert_eq!((machine.cpu.head.budget, machine.cpu.head.icount), (0, 4));
    assert_eq!(machine.regs.pc, SECOND_BLOCK);
    assert_eq!(machine.cpu.tail.a64.stop_tier, StopTier::Budget as u32);
    assert_eq!(machine.cpu.tail.a64.stop_block, 0);
}

#[test]
fn a_jump_to_an_unmapped_page_faults_after_the_block_retired_its_instructions() {
    let mut machine = Machine::new(&[NOP, NOP, NOP, BR_X1]);
    machine.regs.x[1] = UNMAPPED;
    assert_eq!(machine.run(10), kind(TrapKind::Fault));
    assert_eq!(machine.event(), Event { kind: 2, access: 2, addr: UNMAPPED, insn: 0 });
    assert_eq!((machine.cpu.head.budget, machine.cpu.head.icount), (6, 4));
}

#[test]
fn a_jump_to_a_misaligned_pc_reports_it_and_leaves_the_pc_there() {
    let mut machine = Machine::new(&[NOP, NOP, NOP, BR_X1]);
    machine.regs.x[1] = CODE + 2;
    assert_eq!(machine.run(10), kind(TrapKind::Misaligned));
    assert_eq!(machine.event(), Event { kind: 5, access: 0, addr: CODE + 2, insn: 0 });
    assert_eq!(machine.regs.pc, CODE + 2);
}

#[test]
fn a_budget_that_ends_inside_a_block_single_steps_the_instructions_it_can_pay_for() {
    let mut machine = Machine::new(&[NOP, NOP, NOP, NOP, NOP, BR_X1]);
    assert_eq!(machine.run(3), kind(TrapKind::Budget));
    assert_eq!(machine.regs.pc, CODE + 3 * INSTRUCTION);
    assert_eq!((machine.cpu.head.budget, machine.cpu.head.icount), (0, 3));
    assert_eq!(machine.guest.executed, 3);
}

#[test]
fn a_followed_branch_stepped_with_an_interrupt_already_pending_stops_in_the_reference_tier() {
    let mut machine = Machine::new(&[STR_W1_X20, B_FORWARD_TWO, NOP, NOP, NOP, BR_X1]);
    machine.regs.x[1] = 1;
    machine.regs.x[20] = DOORBELL;
    machine.cpu.head.irq_pending = DOORBELL;
    assert_eq!(machine.run(2), kind(TrapKind::Interrupt));
    assert_eq!(machine.cpu.tail.a64.stop_tier, StopTier::Reference as u32);
    assert_eq!(machine.cpu.tail.a64.stop_block, CODE + INSTRUCTION);
    assert_eq!(machine.regs.pc, CODE + 3 * INSTRUCTION);
    assert_eq!((machine.cpu.head.budget, machine.cpu.head.icount), (0, 2));
}

#[test]
fn an_svc_retires_moves_pc_past_itself_and_reports_a_syscall() {
    let mut machine = Machine::new(&[NOP, SVC]);
    assert_eq!(machine.run(10), kind(TrapKind::Syscall));
    assert_eq!(machine.regs.pc, CODE + 2 * INSTRUCTION);
    assert_eq!((machine.cpu.head.budget, machine.cpu.head.icount), (8, 2));
}

#[test]
fn a_breakpoint_does_not_retire_and_reports_its_pc_and_instruction_word() {
    let mut machine = Machine::new(&[NOP, BRK_0X123]);
    assert_eq!(machine.run(10), kind(TrapKind::Breakpoint));
    assert_eq!(
        machine.event(),
        Event { kind: 4, access: 0, addr: CODE + INSTRUCTION, insn: u64::from(BRK_0X123) }
    );
    assert_eq!(machine.regs.pc, CODE + INSTRUCTION);
    assert_eq!(machine.cpu.head.icount, 1);
}

#[test]
fn a_faulting_load_refunds_the_rest_of_the_block_and_leaves_registers_and_pc_precise() {
    let mut machine = Machine::new(&[NOP, NOP, LDR_X1_X2, BR_X1]);
    machine.regs.x[1] = 7;
    machine.regs.x[2] = FAULT_ADDRESS;
    assert_eq!(machine.run(10), kind(TrapKind::Fault));
    assert_eq!(machine.event(), Event { kind: 2, access: 0, addr: FAULT_ADDRESS, insn: 0 });
    assert_eq!(machine.regs.pc, CODE + 2 * INSTRUCTION);
    assert_eq!((machine.regs.x[1], machine.cpu.head.budget, machine.cpu.head.icount), (7, 8, 2));
}

#[test]
fn a_counter_read_gets_the_instructions_retired_before_it_and_the_run_goes_on() {
    let mut machine = Machine::new(&[NOP, NOP, MRS_X0_CNTVCT, BR_X1]);
    machine.regs.x[1] = UNMAPPED;
    machine.cpu.head.icount = SEED_ICOUNT;
    assert_eq!(machine.run(20), kind(TrapKind::Fault));
    assert_eq!(machine.regs.x[0], SEED_ICOUNT + 2);
    assert_eq!(machine.cpu.head.icount, SEED_ICOUNT + 4);
}

#[test]
fn a_counter_read_that_is_single_stepped_gets_the_same_count() {
    let mut machine = Machine::new(&[NOP, NOP, MRS_X0_CNTVCT, BR_X1]);
    machine.cpu.head.icount = SEED_ICOUNT;
    assert_eq!(machine.run(3), kind(TrapKind::Budget));
    assert_eq!(machine.regs.x[0], SEED_ICOUNT + 2);
    assert_eq!(machine.regs.pc, CODE + 3 * INSTRUCTION);
    assert_eq!(machine.cpu.head.icount, SEED_ICOUNT + 3);
}

#[test]
fn a_taken_side_exit_refunds_what_the_block_would_have_run_after_it() {
    let mut machine = Machine::new(&[NOP, CBZ_X0_FORWARD_FOUR, NOP, NOP, NOP, BR_X1]);
    machine.regs.x[1] = UNMAPPED;
    assert_eq!(machine.run(10), kind(TrapKind::Fault));
    assert_eq!(machine.regs.pc, UNMAPPED);
    assert_eq!((machine.cpu.head.budget, machine.cpu.head.icount), (7, 3));
}

#[test]
fn a_not_taken_side_exit_charges_the_whole_block() {
    let mut machine = Machine::new(&[NOP, CBZ_X0_FORWARD_FOUR, NOP, NOP, NOP, BR_X1]);
    machine.regs.x[0] = 1;
    machine.regs.x[1] = UNMAPPED;
    assert_eq!(machine.run(10), kind(TrapKind::Fault));
    assert_eq!((machine.cpu.head.budget, machine.cpu.head.icount), (4, 6));
}

#[test]
fn a_doorbell_rung_inside_a_block_is_taken_at_the_block_end() {
    let mut machine = Machine::new(&[STR_W1_X20, BR_X1]);
    machine.regs.x[1] = 1;
    machine.regs.x[20] = DOORBELL;
    machine.cpu.head.irq_pending = DOORBELL;
    assert_eq!(machine.run(10), kind(TrapKind::Interrupt));
    assert_eq!(machine.cpu.tail.a64.stop_tier, StopTier::Decoded as u32);
    assert_eq!(machine.cpu.tail.a64.stop_block, CODE);
    assert_eq!((machine.cpu.head.budget, machine.cpu.head.icount), (8, 2));
}

#[test]
fn a_doorbell_rung_by_the_first_pass_of_a_self_loop_stops_the_repeats() {
    let mut machine = Machine::new(&[STR_W1_X20, SUB_X0_1, CBNZ_X0_BACK_TWO]);
    machine.regs.x[0] = 5;
    machine.regs.x[1] = 1;
    machine.regs.x[20] = DOORBELL;
    machine.cpu.head.irq_pending = DOORBELL;
    assert_eq!(machine.run(100), kind(TrapKind::Interrupt));
    assert_eq!((machine.regs.x[0], machine.regs.pc), (4, CODE));
    assert_eq!((machine.cpu.head.budget, machine.cpu.head.icount), (97, 3));
}

#[test]
fn an_interrupt_pending_at_entry_is_taken_before_anything_runs() {
    let mut machine = Machine::new(&[NOP, BR_X1]);
    machine.guest.memory.write_bytes(DOORBELL, &1_u32.to_le_bytes());
    machine.cpu.head.irq_pending = DOORBELL;
    assert_eq!(machine.run(10), kind(TrapKind::Interrupt));
    assert_eq!(machine.cpu.tail.a64.stop_tier, StopTier::Entry as u32);
    assert_eq!(machine.cpu.tail.a64.stop_block, 0);
    assert_eq!((machine.cpu.head.budget, machine.cpu.head.icount, machine.regs.pc), (10, 0, CODE));
}

#[test]
fn a_store_into_decoded_code_ends_the_block_after_the_store_and_clears_the_flag() {
    let mut machine = Machine::new(&[STR_X1_X2, NOP, BR_X1]);
    machine.regs.x[1] = 0x1122_3344;
    machine.regs.x[2] = SECOND_PAGE;
    machine.cpu.front.tlb_w[((SECOND_PAGE >> 12) % DTLB) as usize].tag = u64::MAX;
    machine.guest.code_window = Some((SECOND_PAGE, SECOND_PAGE + 7));
    assert_eq!(machine.run(3), kind(TrapKind::Budget));
    assert_eq!(machine.cpu.front.smc, 0);
    assert_eq!(machine.guest.memory.bytes(SECOND_PAGE, 4).unwrap(), 0x1122_3344_u32.to_le_bytes());
    assert_eq!((machine.cpu.head.budget, machine.cpu.head.icount), (0, 3));
    assert_eq!(machine.guest.slow_lookups, 2);
}

#[test]
fn a_loop_through_two_blocks_looks_each_up_once_and_the_hits_after_that_cost_no_slow_lookup() {
    let mut machine = Machine::new(&[NOP, BR_X1]);
    machine.guest.load_code(SECOND_BLOCK, &[NOP, BR_X2]);
    machine.regs.x[1] = SECOND_BLOCK;
    machine.regs.x[2] = CODE;
    assert_eq!(machine.run(8), kind(TrapKind::Budget));
    assert_eq!(machine.guest.slow_lookups, 2);
    assert_eq!(machine.cpu.head.icount, 8);
}

#[test]
fn icount_adds_up_across_calls_and_each_call_starts_from_the_budget_it_is_given() {
    let mut machine = Machine::new(&[NOP, NOP, BR_X1]);
    machine.regs.x[1] = CODE;
    machine.run(3);
    machine.run(6);
    assert_eq!(machine.cpu.head.icount, 9);
    assert_eq!(machine.cpu.head.budget, 0);
}

#[cfg(feature = "multi-cpu")]
mod other_cpu {
    use super::*;

    const SEEN: u64 = 3;
    const BUMPED: u64 = 4;

    fn machine_seeing(epoch: u64, words: &[u32]) -> Machine {
        let mut machine = Machine::new(words);
        machine.cpu.tail.a64.seen_epoch = SEEN;
        machine.guest.memory.write_bytes(EPOCH_ADDRESS, &epoch.to_le_bytes());
        machine
    }

    #[test]
    fn a_code_epoch_bumped_before_the_call_retires_every_translation_at_entry() {
        let mut machine = machine_seeing(BUMPED, &[NOP, BR_X1]);
        machine.regs.x[1] = UNMAPPED;
        machine.run(10);
        assert_eq!(machine.guest.retires, 1);
        assert_eq!(machine.cpu.tail.a64.seen_epoch, BUMPED);
    }

    #[test]
    fn a_code_epoch_bumped_inside_a_block_is_seen_at_that_blocks_end() {
        let mut machine = machine_seeing(SEEN, &[STR_X1_X2, BR_X1]);
        machine.regs.x[1] = BUMPED;
        machine.regs.x[2] = EPOCH_ADDRESS;
        let before = machine.guest.retires;
        machine.cpu.head.budget = 10;
        run(&mut machine.guest, &mut NoJit, &mut machine.cpu, &mut machine.regs);
        assert_eq!(machine.guest.retires, before + 1);
        assert_eq!(machine.cpu.tail.a64.seen_epoch, BUMPED);
    }

    #[test]
    fn a_self_loop_repeats_no_further_pass_once_another_cpu_bumped_the_epoch() {
        let mut machine = machine_seeing(SEEN, &[STR_X1_X2, SUB_X0_1, CBNZ_X0_BACK_TWO]);
        machine.regs.x[0] = 5;
        machine.regs.x[1] = BUMPED;
        machine.regs.x[2] = EPOCH_ADDRESS;
        machine.run(100);
        assert_eq!(machine.cpu.tail.a64.seen_epoch, BUMPED);
        assert_eq!(machine.regs.x[0], 0);
        assert!(machine.guest.retires >= 1);
    }
}

#[test]
fn a_block_found_in_any_way_of_its_set_is_a_hit_that_needs_no_slow_lookup() {
    for way in 0..BLOCK_WAYS {
        let mut machine = Machine::new(&[NOP, BR_X1]);
        machine.regs.x[1] = UNMAPPED;
        let first = machine.guest.lookup_slow(&mut machine.cpu, CODE).unwrap();
        let (found, moved) = (*machine.cpu.block(first), *machine.cpu.block(first + way));
        *machine.cpu.block_mut(first) = moved;
        *machine.cpu.block_mut(first + way) = found;
        machine.run(10);
        assert_eq!(machine.guest.slow_lookups, 2, "way {way}");
        assert_eq!(machine.cpu.head.icount, 2, "way {way}");
        assert_eq!(machine.event().kind, kind(TrapKind::Fault), "way {way}");
    }
}
