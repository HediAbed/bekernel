#![allow(clippy::unwrap_used)]

mod support;

use kwemu_decode::decode;
use kwemu_interp::run_ops::{Pass, run_ops};
use kwemu_interp::{Next, Outcome};
use kwemu_mmu::types::OP_SLOTS;
use kwemu_mmu::{Cpu, Slot};
use kwemu_state::Registers;
use support::*;

const FIRST: usize = 300;
const BLOCK_PC: u64 = 0x2000_0000;
const SUB_X0_1: u32 = 0xd100_0400;
const CBNZ_X0_BACK_ONE: u32 = 0xb5ff_ffe0;
const LDR_X1_X2: u32 = 0xf940_0041;
const NOP: u32 = 0xd503_201f;
const BR_X30: u32 = 0xd61f_03c0;

const MAX_BLOCK_WORDS: usize = 64;
const RESUMED_AFTER: usize = 40;

fn install(cpu: &mut Cpu, first: usize, words: &[u32]) -> (u64, u64) {
    let mut pc = BLOCK_PC;
    for (index, word) in words.iter().enumerate() {
        let op = decode(*word, pc, false).op;
        cpu.ops.slots[first + index] = Slot {
            lo: u64::from_le_bytes([op.kind as u8, op.a, op.b, op.c, op.d, op.e, op.f, op.g]),
            hi: op.imm,
        };
        pc += 4;
    }
    (BLOCK_PC, pc)
}

fn run(words: &[u32], regs: &mut Registers, budget: u64, irq: bool) -> Outcome {
    run_placed(FIRST, 0, words, regs, budget, irq)
}

fn run_placed(
    first: usize,
    resumed_after: usize,
    words: &[u32],
    regs: &mut Registers,
    budget: u64,
    irq: bool,
) -> Outcome {
    let mut cpu = cpu_with_window();
    let mut guest = TestGuest::new();
    let (block_pc, end_pc) = install(&mut cpu, first, words);
    if irq {
        guest.memory.write_bytes(BASE, &1_u32.to_le_bytes());
        cpu.head.irq_pending = BASE;
    }
    regs.pc = 0;
    let pass = Pass { first: first + resumed_after, end_pc, block_pc, block_ops: words.len() as u64, budget };
    run_ops(&mut guest, &mut cpu, regs, pass)
}

#[test]
fn a_counting_loop_runs_its_passes_inside_one_call_and_charges_each_extra_pass() {
    let mut regs = Registers::ZERO;
    regs.x[0] = 5;
    let outcome = run(&[SUB_X0_1, CBNZ_X0_BACK_ONE], &mut regs, 100, false);
    assert_eq!(outcome, Outcome { next: Next::Done, k: 1, left: 92 });
    assert_eq!((regs.x[0], regs.pc), (0, BLOCK_PC + 8));
}

#[test]
fn a_pass_that_does_not_fit_the_budget_ends_at_the_branch_back() {
    let mut regs = Registers::ZERO;
    regs.x[0] = 5;
    let outcome = run(&[SUB_X0_1, CBNZ_X0_BACK_ONE], &mut regs, 1, false);
    assert_eq!(outcome, Outcome { next: Next::Done, k: 1, left: 1 });
    assert_eq!((regs.x[0], regs.pc), (4, BLOCK_PC));
}

#[test]
fn a_budget_of_exactly_one_pass_still_repeats_it() {
    let mut regs = Registers::ZERO;
    regs.x[0] = 5;
    let outcome = run(&[SUB_X0_1, CBNZ_X0_BACK_ONE], &mut regs, 2, false);
    assert_eq!(outcome.left, 0);
    assert_eq!(regs.x[0], 3);
}

#[test]
fn a_pending_interrupt_stops_the_repeats() {
    let mut regs = Registers::ZERO;
    regs.x[0] = 5;
    let outcome = run(&[SUB_X0_1, CBNZ_X0_BACK_ONE], &mut regs, 100, true);
    assert_eq!(outcome, Outcome { next: Next::Done, k: 1, left: 100 });
    assert_eq!(regs.pc, BLOCK_PC);
}

#[test]
fn a_faulting_load_reports_its_position_and_leaves_the_registers_alone() {
    let mut regs = Registers::ZERO;
    regs.x[2] = 0xdead_0000;
    regs.x[1] = 7;
    let outcome = run(&[NOP, NOP, LDR_X1_X2, BR_X30], &mut regs, 10, false);
    assert_eq!(outcome, Outcome { next: Next::Fault, k: 2, left: 10 });
    assert_eq!(regs.x[1], 7);
}

#[test]
fn a_block_that_ends_in_the_last_slot_of_the_arena_runs() {
    let words = [NOP, NOP, LDR_X1_X2, BR_X30];
    let mut regs = Registers::ZERO;
    regs.x[2] = 0xdead_0000;
    regs.x[1] = 7;
    let outcome = run_placed(OP_SLOTS - words.len(), 0, &words, &mut regs, 10, false);
    assert_eq!(outcome, Outcome { next: Next::Fault, k: 2, left: 10 });
    assert_eq!(regs.x[1], 7);
}

#[test]
fn a_counting_loop_in_the_last_slots_of_the_arena_repeats_without_reading_past_it() {
    let words = [SUB_X0_1, CBNZ_X0_BACK_ONE];
    let mut regs = Registers::ZERO;
    regs.x[0] = 5;
    let outcome = run_placed(OP_SLOTS - words.len(), 0, &words, &mut regs, 100, false);
    assert_eq!(outcome, Outcome { next: Next::Done, k: 1, left: 92 });
    assert_eq!((regs.x[0], regs.pc), (0, BLOCK_PC + 8));
}

#[test]
fn a_longest_block_resumed_part_way_through_at_the_end_of_the_arena_runs_to_its_terminator() {
    let mut words = [NOP; MAX_BLOCK_WORDS];
    words[MAX_BLOCK_WORDS - 1] = BR_X30;
    let mut regs = Registers::ZERO;
    let outcome = run_placed(OP_SLOTS - words.len(), RESUMED_AFTER, &words, &mut regs, 0, false);
    assert_eq!(
        outcome,
        Outcome { next: Next::Done, k: (MAX_BLOCK_WORDS - RESUMED_AFTER - 1) as u64, left: 0 }
    );
}
