#![allow(clippy::unwrap_used)]

mod support;

use std::cell::Cell;
use std::rc::Rc;

use kwemu_interp::Guest;
use kwemu_interp::events::StopTier;
use kwemu_interp::jit::{MAX_JL, PAGE_CLOSED};
use kwemu_interp::run;
use kwemu_mmu::arena::{reset_cache, reset_tenured};
use kwemu_mmu::heat::{COMPILED, ENTERED_BIT, REF_BIT, SLOT_MASK};
use kwemu_mmu::table::block_set;
use kwemu_mmu::transfer::{
    BLOCK_OFFSET_MASK, INDEX_SHIFT, NINSN_MASK, NINSN_SHIFT, SLOT_MASK as INFO_SLOT_MASK, SLOT_SHIFT,
};
use kwemu_mmu::{Cpu, Mmu, NoJit};
use kwemu_state::{Registers, TrapKind};
use support::fake_jit::{Acquire, Call, FakeJit, Scripted, Unspent};
use support::*;

const CODE: u64 = BASE;
const SECOND_BLOCK: u64 = BASE + 0x40;
const DOORBELL: u64 = BASE + 0x1800;
const UNMAPPED: u64 = BASE + 4 * PAGE;
const NOP: u32 = 0xd503_201f;
const BR_X1: u32 = 0xd61f_0020;
const SUB_X0_1: u32 = 0xd100_0400;
const CBNZ_X0_BACK_ONE: u32 = 0xb5ff_ffe0;
const ADD_X3_1: u32 = 0x9100_0463;
const ADD_X4_1: u32 = 0x9100_0484;
const FIRST_POOL_ENTRY: u32 = 7;
const SECOND_POOL_ENTRY: u32 = 9;
const COUNTDOWN: u32 = 10;
const LOOP_COUNT: u64 = 100;
const NO_NOTES: [(u32, usize); 0] = [];
const BIG_BUDGET: u64 = 1000;
const THIRD_BLOCK: u64 = BASE + 0x80;
const THIRD_POOL_ENTRY: u32 = 11;
const TABLE_INDEX: u32 = 1234;
const CHAINED_INSNS: u64 = 7;
const ENTERED: u32 = COMPILED | ENTERED_BIT;

struct Machine {
    cpu: Box<Cpu>,
    guest: TestGuest,
    regs: Registers,
}

impl Machine {
    fn new(words: &[u32], initial_state: u32) -> Self {
        let mut guest = TestGuest::new();
        guest.load_code(CODE, words);
        guest.initial_state = initial_state;
        let mut regs = Registers::ZERO;
        regs.pc = CODE;
        regs.x[1] = UNMAPPED;
        Self { cpu: run_cpu(), guest, regs }
    }

    fn run(&mut self, jit: &mut FakeJit, budget: u64) -> u32 {
        self.cpu.head.budget = budget;
        run(&mut self.guest, jit, &mut self.cpu, &mut self.regs)
    }

    fn decode(&mut self, pc: u64, state: u32) -> usize {
        let entry_state = std::mem::replace(&mut self.guest.initial_state, state);
        let block = self.guest.lookup_slow(&mut self.cpu, pc).unwrap();
        self.guest.initial_state = entry_state;
        block
    }

    fn zero_word(&self) -> u64 {
        core::ptr::from_ref(&self.cpu.tail.jit.zero).addr() as u64
    }
}

fn fault() -> u32 {
    TrapKind::Fault as u32
}

#[test]
fn a_block_whose_countdown_ran_out_is_compiled_entered_once_and_charged_once() {
    let mut machine = Machine::new(&[NOP, NOP, BR_X1], 3);
    let mut jit = FakeJit::compiling(FIRST_POOL_ENTRY);
    jit.modules.push_back(Scripted::done(UNMAPPED));
    assert_eq!(machine.run(&mut jit, 20), fault());
    let block = block_set(CODE);
    let expected = Call { pool_entry: FIRST_POOL_ENTRY, irqp: machine.zero_word(), jl: 17, block };
    assert_eq!(jit.calls, vec![expected]);
    assert_eq!(jit.acquired, vec![block]);
    assert_eq!((machine.cpu.head.icount, machine.cpu.head.budget), (3, 17));
    assert_eq!(machine.cpu.tail.jit.entries, 1);
    assert_eq!(machine.cpu.tail.jit.cur, machine.cpu.block_address(block));
    let state = machine.cpu.block(block).jx.st;
    assert_eq!((state & SLOT_MASK, state & REF_BIT != 0, state >= COMPILED), (FIRST_POOL_ENTRY, true, true));
}

#[test]
fn entering_a_compiled_block_whose_referenced_bit_was_cleared_sets_it_again_and_keeps_its_pool_entry() {
    let mut machine = Machine::new(&[NOP, NOP, BR_X1], COMPILED | FIRST_POOL_ENTRY);
    let mut jit = FakeJit::default();
    jit.modules.push_back(Scripted::done(UNMAPPED));
    assert_eq!(machine.run(&mut jit, 20), fault());
    assert_eq!(machine.cpu.block(block_set(CODE)).jx.st, COMPILED | REF_BIT | ENTERED_BIT | FIRST_POOL_ENTRY);
}

#[test]
fn a_block_that_still_has_a_countdown_longer_than_itself_just_counts_it_down() {
    let mut machine = Machine::new(&[NOP, NOP, BR_X1], COUNTDOWN);
    let mut jit = FakeJit::default();
    assert_eq!(machine.run(&mut jit, 20), fault());
    assert_eq!(jit.acquired, Vec::<usize>::new());
    assert_eq!(machine.cpu.block(block_set(CODE)).jx.st, COUNTDOWN - 3);
}

#[test]
fn a_block_that_can_never_be_compiled_is_neither_counted_nor_acquired() {
    let mut machine = Machine::new(&[NOP, NOP, BR_X1], 0);
    let mut jit = FakeJit::default();
    assert_eq!(machine.run(&mut jit, 20), fault());
    assert_eq!(jit.acquired, Vec::<usize>::new());
    assert_eq!(machine.cpu.block(block_set(CODE)).jx.st, 0);
}

#[test]
fn compiled_code_that_hands_back_op_two_leaves_the_rest_of_the_pass_to_the_ops_without_charging_it_twice() {
    let mut machine = Machine::new(&[ADD_X3_1, NOP, ADD_X4_1, NOP, BR_X1], 5);
    let mut jit = FakeJit::compiling(FIRST_POOL_ENTRY);
    jit.modules.push_back(Scripted::hand_back(2, |_, regs| regs.x[3] += 1));
    assert_eq!(machine.run(&mut jit, 20), fault());
    assert_eq!((machine.regs.x[3], machine.regs.x[4]), (1, 1));
    assert_eq!(machine.cpu.tail.jit.handbacks, 1);
    assert_eq!((machine.cpu.head.icount, machine.cpu.head.budget), (5, 15));
}

#[test]
fn a_side_exit_of_a_region_member_refunds_the_instructions_the_member_did_not_run() {
    let mut machine = Machine::new(&[NOP, BR_X1], COMPILED | FIRST_POOL_ENTRY);
    machine.guest.load_code(SECOND_BLOCK, &[NOP, NOP, NOP, NOP, BR_X1]);
    let member = machine.decode(SECOND_BLOCK, COMPILED | FIRST_POOL_ENTRY);
    let member_address = machine.cpu.block_address(member);
    let mut jit = FakeJit::default();
    jit.modules.push_back(Scripted::with(
        kwemu_interp::jit::CODE_SIDE + 1,
        Unspent::Spent(5),
        move |cpu, regs| {
            cpu.tail.jit.cur = member_address;
            regs.pc = UNMAPPED;
        },
    ));
    assert_eq!(machine.run(&mut jit, 20), fault());
    assert_eq!(machine.cpu.head.icount, 4);
}

#[test]
fn a_side_exit_of_the_entered_block_itself_refunds_the_rest_of_that_block() {
    let mut machine = Machine::new(&[NOP, NOP, NOP, NOP, BR_X1], COMPILED | FIRST_POOL_ENTRY);
    let mut jit = FakeJit::default();
    jit.modules.push_back(Scripted::side(2, UNMAPPED));
    assert_eq!(machine.run(&mut jit, 20), fault());
    assert_eq!(machine.cpu.head.icount, 2);
}

#[test]
fn an_interrupt_raised_while_compiled_code_ran_is_taken_in_the_compiled_tier_at_the_last_block() {
    let mut machine = Machine::new(&[NOP, BR_X1], COMPILED | FIRST_POOL_ENTRY);
    machine.cpu.head.irq_pending = EXTERNAL_IRQ;
    let doorbell: Rc<Cell<u32>> = Rc::clone(&machine.guest.external_irq);
    let mut jit = FakeJit::default();
    jit.modules.push_back(Scripted::with(kwemu_interp::jit::CODE_DONE, Unspent::All, move |_, regs| {
        doorbell.set(1);
        regs.pc = UNMAPPED;
    }));
    assert_eq!(machine.run(&mut jit, 20), TrapKind::Interrupt as u32);
    assert_eq!(machine.cpu.tail.a64.stop_tier, StopTier::Compiled as u32);
    assert_eq!(machine.cpu.tail.a64.stop_block, CODE);
    assert_eq!(jit.calls[0].irqp, EXTERNAL_IRQ);
}

#[test]
fn the_module_irq_pointer_is_the_cpu_pointer_when_there_is_one_and_the_same_for_every_entry_of_a_run() {
    let mut machine = Machine::new(&[NOP, BR_X1], COMPILED | FIRST_POOL_ENTRY);
    machine.guest.load_code(SECOND_BLOCK, &[NOP, BR_X1]);
    machine.decode(SECOND_BLOCK, COMPILED | SECOND_POOL_ENTRY);
    machine.cpu.head.irq_pending = DOORBELL;
    let mut jit = FakeJit::default();
    jit.modules.push_back(Scripted::done(SECOND_BLOCK));
    jit.modules.push_back(Scripted::done(UNMAPPED));
    assert_eq!(machine.run(&mut jit, 20), fault());
    assert_eq!(jit.calls.iter().map(|call| call.irqp).collect::<Vec<_>>(), vec![DOORBELL, DOORBELL]);
    assert_eq!(
        jit.calls.iter().map(|call| call.pool_entry).collect::<Vec<_>>(),
        vec![FIRST_POOL_ENTRY, SECOND_POOL_ENTRY]
    );
}

#[test]
fn the_extra_self_loop_budget_given_to_compiled_code_is_capped() {
    let mut machine = Machine::new(&[NOP, BR_X1], COMPILED | FIRST_POOL_ENTRY);
    let mut jit = FakeJit::default();
    jit.modules.push_back(Scripted::done(UNMAPPED));
    assert_eq!(machine.run(&mut jit, 2 * MAX_JL), fault());
    assert_eq!(jit.calls[0].jl, MAX_JL);
    assert_eq!(machine.cpu.head.icount, 2);
}

#[test]
fn a_compile_that_asks_for_another_lookup_gives_the_block_back_its_charge() {
    let mut machine = Machine::new(&[NOP, NOP, BR_X1], 3);
    let mut jit = FakeJit::default();
    jit.acquire_plan.push_back(Acquire::Again);
    jit.acquire_plan.push_back(Acquire::Compile(FIRST_POOL_ENTRY));
    jit.modules.push_back(Scripted::done(UNMAPPED));
    assert_eq!(machine.run(&mut jit, 20), fault());
    assert_eq!(jit.acquired.len(), 2);
    assert_eq!(jit.calls.len(), 1);
    assert_eq!(machine.cpu.head.icount, 3);
}

#[test]
fn a_countdown_that_is_reset_by_the_policy_runs_the_block_interpreted_for_that_pass() {
    let mut machine = Machine::new(&[NOP, NOP, BR_X1], 3);
    let mut jit = FakeJit::default();
    jit.acquire_plan.push_back(Acquire::Reset(COUNTDOWN));
    assert_eq!(machine.run(&mut jit, 20), fault());
    assert_eq!(jit.calls, Vec::new());
    assert_eq!(machine.cpu.block(block_set(CODE)).jx.st, COUNTDOWN);
    assert_eq!(machine.cpu.head.icount, 3);
}

#[test]
fn a_self_loop_counting_down_runs_at_most_its_countdown_in_the_ops_so_its_next_pass_asks_to_compile() {
    let mut machine = Machine::new(&[SUB_X0_1, CBNZ_X0_BACK_ONE, BR_X1], COUNTDOWN);
    machine.regs.x[0] = LOOP_COUNT;
    let mut jit = FakeJit::default();
    assert_eq!(machine.run(&mut jit, BIG_BUDGET), fault());
    assert_eq!(jit.states_seen, vec![1]);
    assert_eq!(machine.regs.x[0], 0);
    assert_eq!(machine.cpu.head.icount, 2 * LOOP_COUNT + 1);
}

fn two_regions(note: bool, closed: bool, member_state: u32) -> FakeJit {
    let mut machine = Machine::new(&[NOP, BR_X1], COMPILED | FIRST_POOL_ENTRY);
    machine.guest.load_code(SECOND_BLOCK, &[NOP, BR_X1]);
    machine.decode(SECOND_BLOCK, member_state);
    if closed {
        machine.cpu.tail.jit.page[FIRST_POOL_ENTRY as usize] = PAGE_CLOSED;
    }
    let mut jit = FakeJit::default();
    jit.note_plan.push_back(note);
    jit.modules.push_back(Scripted::done(SECOND_BLOCK));
    jit.modules.push_back(Scripted::done(UNMAPPED));
    machine.run(&mut jit, 20);
    jit
}

#[test]
fn an_exit_towards_a_block_compiled_in_another_region_is_noted_for_growth() {
    let jit = two_regions(false, false, COMPILED | SECOND_POOL_ENTRY);
    assert_eq!(jit.noted, vec![(FIRST_POOL_ENTRY, block_set(SECOND_BLOCK))]);
    assert_eq!(jit.calls.len(), 2);
}

#[test]
fn an_exit_is_not_noted_when_the_region_is_closed_the_target_is_in_the_same_region_or_not_compiled() {
    assert_eq!(two_regions(false, true, COMPILED | SECOND_POOL_ENTRY).noted, NO_NOTES);
    assert_eq!(two_regions(false, false, COMPILED | FIRST_POOL_ENTRY).noted, NO_NOTES);
    assert_eq!(two_regions(false, false, COUNTDOWN).noted, NO_NOTES);
}

#[test]
fn a_hand_back_in_the_middle_of_a_block_counts_only_the_ops_the_module_ran_and_names_the_op_that_stopped_it()
{
    let mut machine = Machine::new(&[ADD_X3_1, NOP, ADD_X4_1, NOP, BR_X1], 5);
    let mut jit = FakeJit::compiling(FIRST_POOL_ENTRY);
    jit.modules.push_back(Scripted::hand_back(2, |_, regs| regs.x[3] += 1));
    machine.run(&mut jit, 20);
    let counters = &machine.cpu.tail.counters;
    assert_eq!(counters.module_insns, 2);
    assert_eq!(counters.returns, [0; 4]);
    assert_eq!(machine.cpu.head.icount, 5);
    let histogram = &machine.cpu.front.stats.op_hist;
    assert_eq!(histogram[usize::from(kwemu_state::layout::kinds::ADD_I)], 1);
    assert_eq!(histogram.iter().sum::<u64>(), 1);
}

#[test]
fn a_module_that_finishes_the_block_it_entered_is_counted_once_as_done_with_every_op_of_the_block() {
    let mut machine = Machine::new(&[NOP, NOP, BR_X1], COMPILED | FIRST_POOL_ENTRY);
    let mut jit = FakeJit::default();
    jit.modules.push_back(Scripted::done(UNMAPPED));
    machine.run(&mut jit, 20);
    let counters = &machine.cpu.tail.counters;
    assert_eq!((counters.module_insns, counters.returns), (3, [1, 0, 0, 0]));
    assert_eq!(machine.cpu.tail.jit.handbacks, 0);
}

#[test]
fn a_side_exit_counts_what_the_entered_block_and_the_member_ran_net_of_the_refund() {
    let mut machine = Machine::new(&[NOP, BR_X1], COMPILED | FIRST_POOL_ENTRY);
    machine.guest.load_code(SECOND_BLOCK, &[NOP, NOP, NOP, NOP, BR_X1]);
    let member = machine.decode(SECOND_BLOCK, COMPILED | FIRST_POOL_ENTRY);
    let member_address = machine.cpu.block_address(member);
    let mut jit = FakeJit::default();
    jit.modules.push_back(Scripted::with(
        kwemu_interp::jit::CODE_SIDE + 1,
        Unspent::Spent(5),
        move |cpu, regs| {
            cpu.tail.jit.cur = member_address;
            regs.pc = UNMAPPED;
        },
    ));
    machine.run(&mut jit, 20);
    let counters = &machine.cpu.tail.counters;
    assert_eq!((counters.module_insns, counters.returns), (machine.cpu.head.icount, [0, 0, 0, 1]));
}

#[test]
fn the_stop_and_done_side_codes_have_their_own_return_classes() {
    use kwemu_interp::jit::return_class;
    use kwemu_mmu::ModuleReturn;
    assert_eq!(return_class(kwemu_state::layout::values::CODE_DONE as u64), ModuleReturn::Done);
    assert_eq!(return_class(kwemu_state::layout::values::CODE_DONE_SIDE as u64), ModuleReturn::DoneSide);
    assert_eq!(return_class(kwemu_state::layout::values::CODE_DONE_STOP as u64), ModuleReturn::Stop);
    assert_eq!(return_class(kwemu_interp::jit::CODE_SIDE), ModuleReturn::Side);
}

#[test]
fn a_generic_call_from_a_module_is_counted_in_the_group_that_decodes_it() {
    use kwemu_interp::Cx;
    use kwemu_interp::generic::jit_generic;
    use kwemu_mmu::types::GENERIC_GROUPS;

    const FADD_S0_S1_S2: u32 = 0x1e22_2820;
    let mut machine = Machine::new(&[NOP], 0);
    let mut cx = Cx { regs: &mut machine.regs, cpu: &mut machine.cpu, guest: &mut machine.guest, end_pc: 0 };
    for word in [NOP, NOP, FADD_S0_S1_S2] {
        assert_eq!(jit_generic(&mut cx, word, CODE), kwemu_interp::generic::JIT_RETIRED);
    }
    let groups = &machine.cpu.tail.counters.generic_group;
    assert_eq!(groups.iter().sum::<u64>(), 3);
    assert_eq!(groups[kwemu_exec::Group::Branch as usize], 2);
    assert_eq!(groups[kwemu_exec::Group::Fp as usize], 1);
    assert_eq!(groups.len(), GENERIC_GROUPS);
}

type Event = fn(&mut Machine);

fn cached(cpu: &Cpu, pc: u64) -> bool {
    cpu.tail.chain.find(pc).is_some()
}

fn info_of(cpu: &Cpu, pc: u64) -> u64 {
    cpu.tail.chain.find(pc).unwrap()
}

fn chaining_machine() -> (Machine, FakeJit) {
    let mut machine = Machine::new(&[NOP, NOP, BR_X1], ENTERED | FIRST_POOL_ENTRY);
    machine.guest.load_code(SECOND_BLOCK, &[NOP, BR_X1]);
    machine.decode(SECOND_BLOCK, ENTERED | SECOND_POOL_ENTRY);
    let jit = FakeJit { chain: Some(TABLE_INDEX), ..FakeJit::default() };
    (machine, jit)
}

#[test]
fn a_block_entered_again_after_a_missed_chain_probe_is_remembered_with_its_offset_size_pool_entry_and_index()
{
    let (mut machine, mut jit) = chaining_machine();
    jit.modules.push_back(Scripted::done(SECOND_BLOCK));
    jit.modules.push_back(Scripted::done(UNMAPPED));
    assert_eq!(machine.run(&mut jit, 20), fault());
    assert!(cached(&machine.cpu, SECOND_BLOCK) && !cached(&machine.cpu, CODE));
    let info = info_of(&machine.cpu, SECOND_BLOCK);
    let base = core::ptr::from_ref(&*machine.cpu).addr() as u64;
    let block = machine.cpu.block_address(block_set(SECOND_BLOCK)) - base;
    assert_eq!(info & BLOCK_OFFSET_MASK, block);
    assert_eq!((info >> NINSN_SHIFT) & NINSN_MASK, 2);
    assert_eq!((info >> SLOT_SHIFT) & INFO_SLOT_MASK, u64::from(SECOND_POOL_ENTRY));
    assert_eq!(info >> INDEX_SHIFT, u64::from(TABLE_INDEX));
}

#[test]
fn a_block_entered_for_the_first_time_is_not_remembered_even_after_a_missed_chain_probe() {
    let mut machine = Machine::new(&[NOP, NOP, BR_X1], ENTERED | FIRST_POOL_ENTRY);
    machine.guest.load_code(SECOND_BLOCK, &[NOP, BR_X1]);
    machine.decode(SECOND_BLOCK, COMPILED | SECOND_POOL_ENTRY);
    let mut jit = FakeJit { chain: Some(TABLE_INDEX), ..FakeJit::default() };
    jit.modules.push_back(Scripted::done(SECOND_BLOCK));
    jit.modules.push_back(Scripted::done(UNMAPPED));
    assert_eq!(machine.run(&mut jit, 20), fault());
    assert!(!cached(&machine.cpu, SECOND_BLOCK));
    assert_ne!(machine.cpu.block(block_set(SECOND_BLOCK)).jx.st & ENTERED_BIT, 0);
    machine.regs.pc = CODE;
    jit.modules.push_back(Scripted::done(SECOND_BLOCK));
    jit.modules.push_back(Scripted::done(UNMAPPED));
    assert_eq!(machine.run(&mut jit, 20), fault());
    assert!(cached(&machine.cpu, SECOND_BLOCK));
}

#[test]
fn a_block_entered_again_without_a_missed_chain_probe_before_it_is_not_remembered() {
    let (mut machine, mut jit) = chaining_machine();
    jit.modules.push_back(Scripted::done(UNMAPPED));
    assert_eq!(machine.run(&mut jit, 20), fault());
    assert!(!cached(&machine.cpu, CODE));
    jit.modules.push_back(Scripted::hand_back(1, |_, _| {}));
    jit.modules.push_back(Scripted::done(UNMAPPED));
    machine.regs.pc = CODE;
    machine.run(&mut jit, 20);
    assert!(!cached(&machine.cpu, CODE));
}

#[test]
fn a_stop_return_and_a_hand_back_are_not_chain_probe_misses() {
    let (mut machine, mut jit) = chaining_machine();
    jit.modules.push_back(Scripted::with(
        kwemu_state::layout::values::CODE_DONE_STOP as u64,
        Unspent::All,
        |_, regs| regs.pc = SECOND_BLOCK,
    ));
    jit.modules.push_back(Scripted::done(UNMAPPED));
    assert_eq!(machine.run(&mut jit, 20), fault());
    assert!(!cached(&machine.cpu, SECOND_BLOCK));
}

#[test]
fn without_chaining_nothing_is_remembered_and_no_exit_is_counted_as_a_missed_transfer() {
    let (mut machine, mut jit) = chaining_machine();
    jit.chain = None;
    jit.modules.push_back(Scripted::done(SECOND_BLOCK));
    jit.modules.push_back(Scripted::done(UNMAPPED));
    assert_eq!(machine.run(&mut jit, 20), fault());
    assert!(!cached(&machine.cpu, CODE) && !cached(&machine.cpu, SECOND_BLOCK));
    assert_eq!(machine.cpu.tail.counters.chain_misses, 0);
}

#[test]
fn an_exit_that_could_not_chain_is_counted_but_a_stop_a_hand_back_and_a_side_exit_of_a_hand_back_are_not() {
    let (mut machine, mut jit) = chaining_machine();
    jit.modules.push_back(Scripted::done(SECOND_BLOCK));
    jit.modules.push_back(Scripted::done(UNMAPPED));
    machine.run(&mut jit, 20);
    assert_eq!(machine.cpu.tail.counters.chain_misses, 2);
    let (mut machine, mut jit) = chaining_machine();
    jit.modules.push_back(Scripted::with(
        kwemu_state::layout::values::CODE_DONE_STOP as u64,
        Unspent::All,
        |_, regs| regs.pc = UNMAPPED,
    ));
    machine.run(&mut jit, 20);
    assert_eq!(machine.cpu.tail.counters.chain_misses, 0);
    let (mut machine, mut jit) = chaining_machine();
    jit.modules.push_back(Scripted::hand_back(1, |_, _| {}));
    machine.run(&mut jit, 20);
    assert_eq!(machine.cpu.tail.counters.chain_misses, 0);
}

fn landing_in(machine: &mut Machine, slot: u32, home: u32) -> impl FnMut(&mut Cpu, &mut Registers) + 'static {
    machine.guest.load_code(THIRD_BLOCK, &[NOP, BR_X1]);
    let landed = machine.decode(THIRD_BLOCK, COMPILED | home);
    let address = machine.cpu.block_address(landed);
    move |cpu, regs| {
        cpu.tail.jit.cur = address;
        cpu.tail.chain.cur_slot = slot;
        regs.pc = SECOND_BLOCK;
    }
}

#[test]
fn growth_after_a_chain_is_counted_for_the_module_that_finally_returned_not_the_one_entered() {
    let (mut machine, mut jit) = chaining_machine();
    let landing = landing_in(&mut machine, THIRD_POOL_ENTRY, THIRD_POOL_ENTRY);
    jit.modules.push_back(Scripted::with(kwemu_interp::jit::CODE_DONE, Unspent::All, landing));
    jit.modules.push_back(Scripted::done(UNMAPPED));
    assert_eq!(machine.run(&mut jit, 20), fault());
    assert_eq!(jit.noted, vec![(THIRD_POOL_ENTRY, block_set(SECOND_BLOCK))]);
}

#[test]
fn the_block_a_chain_ended_in_is_marked_as_referenced_when_it_belongs_to_the_module_that_ran() {
    let (mut machine, mut jit) = chaining_machine();
    let landing = landing_in(&mut machine, THIRD_POOL_ENTRY, THIRD_POOL_ENTRY);
    jit.modules.push_back(Scripted::with(kwemu_interp::jit::CODE_DONE, Unspent::All, landing));
    jit.modules.push_back(Scripted::done(UNMAPPED));
    machine.run(&mut jit, 20);
    let landed = machine.cpu.block(block_set(THIRD_BLOCK)).jx.st;
    assert_eq!(landed, COMPILED | THIRD_POOL_ENTRY | REF_BIT);
}

#[test]
fn a_chain_that_ended_in_a_guest_copy_leaves_the_home_module_of_that_block_unmarked() {
    let (mut machine, mut jit) = chaining_machine();
    let landing = landing_in(&mut machine, THIRD_POOL_ENTRY, SECOND_POOL_ENTRY);
    jit.modules.push_back(Scripted::with(kwemu_interp::jit::CODE_DONE, Unspent::All, landing));
    jit.modules.push_back(Scripted::done(UNMAPPED));
    machine.run(&mut jit, 20);
    assert_eq!(machine.cpu.block(block_set(THIRD_BLOCK)).jx.st, COMPILED | SECOND_POOL_ENTRY);
}

#[test]
fn a_module_that_stays_in_the_entered_block_adds_no_mark_beyond_the_entry_one() {
    let (mut machine, mut jit) = chaining_machine();
    jit.modules.push_back(Scripted::done(UNMAPPED));
    machine.run(&mut jit, 20);
    assert_eq!(machine.cpu.block(block_set(SECOND_BLOCK)).jx.st, ENTERED | SECOND_POOL_ENTRY);
}

#[test]
fn a_chain_that_spent_budget_in_several_modules_is_charged_for_all_of_it() {
    let (mut machine, mut jit) = chaining_machine();
    let landing = landing_in(&mut machine, THIRD_POOL_ENTRY, THIRD_POOL_ENTRY);
    jit.modules.push_back(Scripted::with(
        kwemu_interp::jit::CODE_DONE,
        Unspent::Spent(CHAINED_INSNS),
        landing,
    ));
    jit.modules.push_back(Scripted::done(UNMAPPED));
    assert_eq!(machine.run(&mut jit, 20), fault());
    let entered = 3;
    let second_block = 2;
    assert_eq!(machine.cpu.head.icount, entered + CHAINED_INSNS + second_block);
    assert_eq!(machine.cpu.tail.counters.module_insns, entered + CHAINED_INSNS + second_block);
}

#[test]
fn a_chain_that_used_up_the_budget_ends_the_run_with_a_budget_stop_at_the_pc_it_left() {
    let (mut machine, mut jit) = chaining_machine();
    let landing = landing_in(&mut machine, THIRD_POOL_ENTRY, THIRD_POOL_ENTRY);
    jit.modules.push_back(Scripted::with(kwemu_interp::jit::CODE_DONE, Unspent::Spent(17), landing));
    assert_eq!(machine.run(&mut jit, 20), TrapKind::Budget as u32);
    assert_eq!(machine.cpu.head.icount, 20);
    assert_eq!(machine.cpu.head.budget, 0);
    assert_eq!(machine.regs.pc, SECOND_BLOCK);
    assert_eq!(jit.calls.len(), 1);
}

#[test]
fn an_interrupt_raised_while_a_chain_ran_is_taken_at_the_block_the_chain_ended_in() {
    let (mut machine, mut jit) = chaining_machine();
    machine.cpu.head.irq_pending = EXTERNAL_IRQ;
    let doorbell: Rc<Cell<u32>> = Rc::clone(&machine.guest.external_irq);
    let mut landing = landing_in(&mut machine, THIRD_POOL_ENTRY, THIRD_POOL_ENTRY);
    jit.modules.push_back(Scripted::with(
        kwemu_interp::jit::CODE_DONE,
        Unspent::Spent(CHAINED_INSNS),
        move |cpu, regs| {
            landing(cpu, regs);
            doorbell.set(1);
        },
    ));
    assert_eq!(machine.run(&mut jit, 20), TrapKind::Interrupt as u32);
    assert_eq!(machine.cpu.tail.a64.stop_tier, StopTier::Compiled as u32);
    assert_eq!(machine.cpu.tail.a64.stop_block, THIRD_BLOCK);
    assert_eq!(jit.calls.len(), 1);
}

fn warmed_chain(machine: &mut Machine, jit: &mut FakeJit) {
    jit.modules.push_back(Scripted::done(SECOND_BLOCK));
    jit.modules.push_back(Scripted::done(CODE));
    jit.modules.push_back(Scripted::done(UNMAPPED));
    assert_eq!(machine.run(jit, 20), fault());
    assert!(cached(&machine.cpu, CODE) && cached(&machine.cpu, SECOND_BLOCK));
}

fn transfer_is_remembered_after(event: impl FnOnce(&mut Machine)) -> bool {
    let (mut machine, mut jit) = chaining_machine();
    warmed_chain(&mut machine, &mut jit);
    event(&mut machine);
    cached(&machine.cpu, SECOND_BLOCK)
}

#[test]
fn a_transfer_stays_remembered_when_nothing_happened() {
    assert!(transfer_is_remembered_after(|_| {}));
}

#[test]
fn every_event_that_can_change_what_a_pc_runs_makes_the_transfer_miss() {
    let events: [(&str, Event); 7] = [
        ("flush of everything", |machine| machine.cpu.flush_all()),
        ("flush of a range holding the target", |machine| {
            machine.cpu.flush_range(SECOND_BLOCK, SECOND_BLOCK + 4);
        }),
        ("retire of every generation", |machine| machine.cpu.retire_all()),
        ("instruction cache invalidation of the target page", |machine| {
            Mmu::of(&mut machine.cpu, &mut machine.guest).ic_invalidate(SECOND_BLOCK);
        }),
        ("cache reset", |machine| reset_cache(&mut NoJit, &mut machine.cpu)),
        ("tenured ring reset", |machine| reset_tenured(&mut NoJit, &mut machine.cpu)),
        ("a code epoch bumped by another cpu", |machine| machine.guest.retire_all(&mut machine.cpu)),
    ];
    for (name, event) in events {
        assert!(!transfer_is_remembered_after(event), "{name}");
    }
}

#[test]
fn a_range_flush_far_from_the_target_keeps_the_transfer() {
    assert!(transfer_is_remembered_after(|machine| {
        machine.cpu.flush_range(DOORBELL + 64 * PAGE, DOORBELL + 65 * PAGE);
    }));
}

#[test]
fn a_run_after_an_event_enters_modules_again_through_the_run_loop_and_fills_the_cache_again() {
    let (mut machine, mut jit) = chaining_machine();
    warmed_chain(&mut machine, &mut jit);
    machine.cpu.flush_all();
    assert!(!cached(&machine.cpu, CODE));
    machine.regs.pc = CODE;
    jit.modules.push_back(Scripted::done(SECOND_BLOCK));
    jit.modules.push_back(Scripted::done(UNMAPPED));
    assert_eq!(machine.run(&mut jit, 20), fault());
    assert!(cached(&machine.cpu, SECOND_BLOCK) && !cached(&machine.cpu, CODE));
}

#[cfg(feature = "multi-cpu")]
#[test]
fn an_instruction_cache_invalidate_on_another_cpu_empties_the_transfers_before_the_next_block_runs() {
    let (mut machine, mut jit) = chaining_machine();
    warmed_chain(&mut machine, &mut jit);
    machine.guest.memory.write_bytes(EPOCH_ADDRESS, &1_u64.to_le_bytes());
    machine.regs.pc = CODE;
    jit.modules.push_back(Scripted::done(UNMAPPED));
    assert_eq!(machine.run(&mut jit, 20), fault());
    assert_eq!(machine.guest.retires, 1);
    assert!(!cached(&machine.cpu, SECOND_BLOCK));
}
