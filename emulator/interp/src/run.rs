#![expect(clippy::inline_always)]

use kwemu_exec::Completion;
use kwemu_exec::families::branch::finish_counter;
use kwemu_mmu::counting::COUNTING;
use kwemu_mmu::heat::NEVER;
use kwemu_mmu::{Cpu, LookupError};
use kwemu_state::{Registers, TrapKind};

use crate::block::{first_op, pc_at};
use crate::coherence::{epoch_check, interrupt_pending};
use crate::events::{StopTier, fault_event, misaligned_event, stop_event, trap_event};
use crate::guest::Guest;
use crate::jit::{
    CODE_SIDE, Go, JitPolicy, Left, MAX_JL, ModuleResult, block_state, count_finished, count_handed_back,
    enter, handed_back, landed_slot, last_block, loop_done, module_irq_pointer, note_exit, ready, slot_index,
};
use crate::pass::{Next, Outcome};
use crate::run_ops::{Pass, run_ops};

#[derive(Clone, Copy, Debug)]
struct Loop {
    start: u64,
    left: u64,
    region: u32,
    left_region: bool,
    probe_missed: bool,
    irq: u64,
    irqp: u64,
}

#[derive(Clone, Copy, Debug)]
struct ModuleEntry {
    insns: u64,
    charged: u64,
}

impl ModuleEntry {
    #[inline(always)]
    fn open(cpu: &Cpu, block: usize, charged: u64) -> Self {
        let insns = if COUNTING { u64::from(cpu.block(block).ninsn) } else { 0 };
        Self { insns, charged }
    }

    #[inline(always)]
    const fn retired(self, left: u64) -> u64 {
        self.insns.wrapping_add(self.charged.wrapping_sub(left))
    }
}

#[derive(Clone, Copy, Debug)]
struct Plan {
    block: usize,
    resume: usize,
    cap: u64,
}

enum Entered {
    Left(Option<u32>),
    HandedBack(Plan),
}

impl Loop {
    #[inline(always)]
    fn new<J: JitPolicy>(cpu: &Cpu) -> Self {
        let irqp = if J::ENABLED { module_irq_pointer(cpu) } else { 0 };
        Self {
            start: cpu.head.budget,
            left: cpu.head.budget,
            region: 0,
            left_region: false,
            probe_missed: false,
            irq: cpu.head.irq_pending,
            irqp,
        }
    }

    #[inline(always)]
    const fn charge(&mut self, count: u64) {
        self.left = self.left.wrapping_sub(count);
    }

    #[inline(always)]
    const fn refund(&mut self, count: u64) {
        self.left = self.left.wrapping_add(count);
    }

    #[inline(always)]
    const fn retired_now(&self, icount: u64) -> u64 {
        icount.wrapping_add(self.start.wrapping_sub(self.left))
    }
}

#[inline(always)]
fn index_of(count: u64) -> usize {
    usize::try_from(count).unwrap_or(usize::MAX)
}

pub fn run<G: Guest, J: JitPolicy>(guest: &mut G, jit: &mut J, cpu: &mut Cpu, regs: &mut Registers) -> u32 {
    let mut state = Loop::new::<J>(cpu);
    let kind = drive(guest, jit, cpu, regs, &mut state);
    cpu.head.budget = state.left;
    cpu.head.icount = cpu.head.icount.wrapping_add(state.start.wrapping_sub(state.left));
    kind
}

#[inline(always)]
fn drive<G: Guest, J: JitPolicy>(
    guest: &mut G,
    jit: &mut J,
    cpu: &mut Cpu,
    regs: &mut Registers,
    state: &mut Loop,
) -> u32 {
    epoch_check(guest, cpu);
    if interrupt_pending(guest, state.irq) {
        return stop_event(cpu, TrapKind::Interrupt, StopTier::Entry, 0);
    }
    loop {
        if let Some(kind) = turn(guest, jit, cpu, regs, state) {
            return kind;
        }
    }
}

#[inline(always)]
pub fn lookup<G: Guest>(guest: &mut G, cpu: &mut Cpu, pc: u64) -> Result<usize, LookupError> {
    match cpu.lookup_hit(pc) {
        Some(block) => Ok(block),
        None => guest.lookup_slow(cpu, pc),
    }
}

#[inline(always)]
fn lookup_event(cpu: &mut Cpu, pc: u64, error: LookupError) -> u32 {
    match error {
        LookupError::Misaligned => misaligned_event(cpu, pc),
        LookupError::PageFault => fault_event(cpu),
    }
}

#[inline(always)]
fn turn<G: Guest, J: JitPolicy>(
    guest: &mut G,
    jit: &mut J,
    cpu: &mut Cpu,
    regs: &mut Registers,
    state: &mut Loop,
) -> Option<u32> {
    if state.left == 0 {
        return Some(stop_event(cpu, TrapKind::Budget, StopTier::Budget, 0));
    }
    let pc = regs.pc;
    let block = match lookup(guest, cpu, pc) {
        Ok(block) => block,
        Err(error) => return Some(lookup_event(cpu, pc, error)),
    };
    if J::ENABLED && state.left_region {
        state.left_region = false;
        if note_exit(jit, cpu, state.region, block) {
            return None;
        }
    }
    let probe_missed = core::mem::take(&mut state.probe_missed);
    let ninsn = u64::from(cpu.block(block).ninsn);
    if ninsn > state.left {
        return single_step(guest, cpu, regs, state, pc);
    }
    state.charge(ninsn);
    run_block(guest, jit, cpu, regs, state, (block, probe_missed))
}

#[inline(always)]
fn run_block<G: Guest, J: JitPolicy>(
    guest: &mut G,
    jit: &mut J,
    cpu: &mut Cpu,
    regs: &mut Registers,
    state: &mut Loop,
    (block, probe_missed): (usize, bool),
) -> Option<u32> {
    let mut plan = Plan { block, resume: 0, cap: state.left };
    if J::ENABLED {
        match ready(jit, cpu, block) {
            Go::Again => {
                state.refund(u64::from(cpu.block(block).ninsn));
                return None;
            }
            Go::Compiled => match enter_module(guest, jit, cpu, regs, state, (block, probe_missed)) {
                Entered::Left(flow) => return flow,
                Entered::HandedBack(back) => plan = back,
            },
            Go::Interp => {
                let st = block_state(cpu, block);
                if st != NEVER {
                    plan.cap = state.left.min(u64::from(st));
                }
            }
        }
    }
    interpret::<G, J>(guest, cpu, regs, state, plan)
}

#[inline(always)]
fn enter_module<G: Guest, J: JitPolicy>(
    guest: &mut G,
    jit: &mut J,
    cpu: &mut Cpu,
    regs: &mut Registers,
    state: &mut Loop,
    (block, probe_missed): (usize, bool),
) -> Entered {
    let entry = ModuleEntry::open(cpu, block, state.left);
    let jl = state.left.min(MAX_JL);
    let entered = slot_index(cpu, block);
    let result = ModuleResult::of(enter(jit, cpu, regs, block, (state.irqp, jl), probe_missed));
    state.left = state.left.wrapping_sub(jl).wrapping_add(result.unspent);
    let last = last_block(cpu);
    state.region = landed_slot(cpu, entered, last);
    if result.finished() {
        if result.side_exit() {
            let rest = u64::from(cpu.block(last).ninsn).wrapping_sub(result.code - CODE_SIDE + 1);
            state.refund(rest);
        }
        if COUNTING {
            count_finished(cpu, result.code, entry.retired(state.left));
        }
        state.left_region = true;
        state.probe_missed = result.left_by_chain_probe();
        let block_pc = cpu.block(last).pc;
        return Entered::Left(block_end(guest, cpu, state, StopTier::Compiled, block_pc));
    }
    let resume = index_of(result.code);
    handed_back(cpu);
    if COUNTING {
        let interpreted_tail = u64::from(cpu.block(last).ninsn).wrapping_sub(result.code);
        let retired = entry.retired(state.left).wrapping_sub(interpreted_tail);
        count_handed_back(cpu, Left { block: last, resume, retired });
    }
    Entered::HandedBack(Plan { block: last, resume, cap: 0 })
}

#[inline(always)]
fn interpret<G: Guest, J: JitPolicy>(
    guest: &mut G,
    cpu: &mut Cpu,
    regs: &mut Registers,
    state: &mut Loop,
    plan: Plan,
) -> Option<u32> {
    let (first, end_pc, block_pc, block_ops) = {
        let block = cpu.block(plan.block);
        (first_op(cpu, block), block.end_pc, block.pc, u64::from(block.ninsn))
    };
    regs.pc = 0;
    let pass = Pass { first: first + plan.resume, end_pc, block_pc, block_ops, budget: plan.cap };
    let outcome = run_ops(guest, cpu, regs, pass);
    finish_pass::<G, J>(guest, cpu, regs, state, (plan, block_pc, block_ops), outcome)
}

#[inline(always)]
fn finish_pass<G: Guest, J: JitPolicy>(
    guest: &mut G,
    cpu: &mut Cpu,
    regs: &mut Registers,
    state: &mut Loop,
    (plan, block_pc, ninsn): (Plan, u64, u64),
    outcome: Outcome,
) -> Option<u32> {
    let passes = plan.cap.wrapping_sub(outcome.left);
    state.charge(passes);
    if J::ENABLED && passes != 0 {
        loop_done(cpu, plan.block, passes);
    }
    let retired = (plan.resume as u64).wrapping_add(outcome.k);
    match outcome.next {
        Next::Done | Next::Cont => {}
        Next::Side => state.refund(ninsn.wrapping_sub(retired.wrapping_add(1))),
        early => return leave_early(guest, cpu, regs, state, (plan.block, retired), early),
    }
    block_end(guest, cpu, state, StopTier::Decoded, block_pc)
}

#[inline(always)]
fn block_end<G: Guest>(
    guest: &mut G,
    cpu: &mut Cpu,
    state: &Loop,
    tier: StopTier,
    block_pc: u64,
) -> Option<u32> {
    if interrupt_pending(guest, state.irq) {
        return Some(stop_event(cpu, TrapKind::Interrupt, tier, block_pc));
    }
    epoch_check(guest, cpu);
    None
}

#[inline(always)]
fn pc_after(cpu: &Cpu, block: usize, retired: u64) -> u64 {
    pc_at(cpu, cpu.block(block), index_of(retired))
}

#[inline(always)]
fn leave_early<G: Guest>(
    guest: &mut G,
    cpu: &mut Cpu,
    regs: &mut Registers,
    state: &mut Loop,
    (block, retired): (usize, u64),
    next: Next,
) -> Option<u32> {
    let (block_pc, ninsn) = (cpu.block(block).pc, u64::from(cpu.block(block).ninsn));
    state.refund(ninsn.wrapping_sub(retired));
    cpu.front.smc = 0;
    match next {
        Next::Fault => {
            regs.pc = pc_after(cpu, block, retired);
            return Some(fault_event(cpu));
        }
        Next::Trap => {
            regs.pc = pc_after(cpu, block, retired);
            if cpu.hart.trap == TrapKind::Syscall as u32 {
                state.charge(1);
            }
            return Some(trap_event(cpu, regs));
        }
        Next::Counter => {
            regs.pc = pc_after(cpu, block, retired);
            finish_counter(regs, &cpu.hart, state.retired_now(cpu.head.icount));
            state.charge(1);
        }
        Next::Stop => {
            state.charge(1);
            regs.pc = pc_after(cpu, block, retired.wrapping_add(1));
        }
        Next::Done | Next::Cont | Next::Side => {}
    }
    block_end(guest, cpu, state, StopTier::Decoded, block_pc)
}

#[inline(always)]
fn single_step<G: Guest>(
    guest: &mut G,
    cpu: &mut Cpu,
    regs: &mut Registers,
    state: &mut Loop,
    block_pc: u64,
) -> Option<u32> {
    let completion = match guest.fetch(cpu, regs.pc) {
        Some(word) => guest.exec(cpu, regs, word),
        None => Completion::Fault,
    };
    cpu.front.smc = 0;
    match completion {
        Completion::Next => state.charge(1),
        Completion::Jump => {
            state.charge(1);
            if interrupt_pending(guest, state.irq) {
                return Some(stop_event(cpu, TrapKind::Interrupt, StopTier::Reference, block_pc));
            }
        }
        Completion::Trap => return stepped_trap(cpu, regs, state),
        Completion::Fault => return Some(fault_event(cpu)),
        Completion::Unported => unreachable!(),
    }
    None
}

#[inline(always)]
fn stepped_trap(cpu: &mut Cpu, regs: &mut Registers, state: &mut Loop) -> Option<u32> {
    if cpu.hart.trap == TrapKind::Counter as u32 {
        finish_counter(regs, &cpu.hart, state.retired_now(cpu.head.icount));
        state.charge(1);
        return None;
    }
    if cpu.hart.trap == TrapKind::Syscall as u32 {
        state.charge(1);
    }
    Some(trap_event(cpu, regs))
}
