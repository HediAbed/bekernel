#![expect(clippy::inline_always)]

use kwemu_mmu::counting::COUNTING;
pub use kwemu_mmu::heat::RESULT_LEFT_SHIFT;
use kwemu_mmu::heat::{COMPILED, ENTERED_BIT, NEVER, REF_BIT, SLOT_MASK};
use kwemu_mmu::{CompiledCode, Cpu, ModuleReturn, NoJit};
use kwemu_state::Registers;
use kwemu_state::layout::values;

use crate::block::first_op;

pub const MAX_JL: u64 = values::MAX_JL;
pub const PAGE_CLOSED: u64 = values::PAGE_CLOSED;
pub const CODE_DONE: u64 = values::CODE_DONE as u64;
pub const CODE_SIDE: u64 = values::CODE_SIDE as u64;
const CODE_DONE_SIDE: u64 = values::CODE_DONE_SIDE as u64;
const CODE_DONE_STOP: u64 = values::CODE_DONE_STOP as u64;
pub const RESULT_CODE_MASK: u64 = u8::MAX as u64;
const MIN_COUNTDOWN: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    Interp,
    Compiled,
    Again,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleCall {
    pub pool_entry: u32,
    pub irqp: u64,
    pub jl: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleResult {
    pub code: u64,
    pub unspent: u64,
}

impl ModuleResult {
    #[inline(always)]
    #[must_use]
    pub const fn of(packed: u64) -> Self {
        Self { code: packed & RESULT_CODE_MASK, unspent: packed >> RESULT_LEFT_SHIFT }
    }

    #[inline(always)]
    #[must_use]
    pub const fn finished(self) -> bool {
        self.code >= CODE_DONE
    }

    #[inline(always)]
    #[must_use]
    pub const fn side_exit(self) -> bool {
        self.code >= CODE_SIDE
    }

    #[inline(always)]
    #[must_use]
    pub const fn left_by_chain_probe(self) -> bool {
        self.code == CODE_DONE || self.code == CODE_DONE_SIDE
    }

    #[inline(always)]
    #[must_use]
    pub const fn left_to_run(self) -> bool {
        self.finished() && self.code != CODE_DONE_STOP
    }
}

pub trait JitPolicy: CompiledCode {
    const ENABLED: bool;

    fn acquire(&mut self, cpu: &mut Cpu, block: usize) -> bool;

    fn note_hot(&mut self, cpu: &mut Cpu, pool_entry: u32, block: usize) -> bool;

    fn call_module(&mut self, cpu: &mut Cpu, regs: &mut Registers, call: ModuleCall) -> u64;

    fn chain_index(&self, cpu: &Cpu, pool_entry: u32) -> Option<u32>;
}

impl JitPolicy for NoJit {
    const ENABLED: bool = false;

    fn acquire(&mut self, _cpu: &mut Cpu, _block: usize) -> bool {
        false
    }

    fn note_hot(&mut self, _cpu: &mut Cpu, _pool_entry: u32, _block: usize) -> bool {
        false
    }

    fn call_module(&mut self, _cpu: &mut Cpu, _regs: &mut Registers, call: ModuleCall) -> u64 {
        call.jl << RESULT_LEFT_SHIFT
    }

    fn chain_index(&self, _cpu: &Cpu, _pool_entry: u32) -> Option<u32> {
        None
    }
}

mod state {
    use kwemu_mmu::counting::count;
    use kwemu_mmu::types::POOL_ENTRIES;
    use kwemu_mmu::{Cpu, ModuleReturn};

    use super::PAGE_CLOSED;

    const POOL_MASK: usize = POOL_ENTRIES - 1;

    #[inline(always)]
    pub const fn record_entry(cpu: &mut Cpu, block_address: u64, pool_entry: u32) {
        cpu.tail.jit.entries = cpu.tail.jit.entries.wrapping_add(1);
        cpu.tail.jit.cur = block_address;
        cpu.tail.chain.cur_slot = pool_entry;
    }

    #[inline(always)]
    pub const fn running_slot(cpu: &Cpu) -> u32 {
        cpu.tail.chain.cur_slot
    }

    #[inline(always)]
    pub const fn record_chain_miss(cpu: &mut Cpu) {
        count(&mut cpu.tail.counters.chain_misses, 1);
    }

    #[inline(always)]
    pub const fn left_from(cpu: &Cpu) -> u64 {
        cpu.tail.jit.cur
    }

    #[inline(always)]
    pub const fn record_handback(cpu: &mut Cpu) {
        cpu.tail.jit.handbacks = cpu.tail.jit.handbacks.wrapping_add(1);
    }

    #[inline(always)]
    pub const fn record_module_insns(cpu: &mut Cpu, retired: u64) {
        count(&mut cpu.tail.counters.module_insns, retired);
    }

    #[inline(always)]
    pub const fn record_return(cpu: &mut Cpu, class: ModuleReturn) {
        count(&mut cpu.tail.counters.returns[class as usize], 1);
    }

    #[inline(always)]
    pub fn record_handback_kind(cpu: &mut Cpu, kind: u8) {
        if let Some(slot) = cpu.front.stats.op_hist.get_mut(usize::from(kind)) {
            count(slot, 1);
        }
    }

    #[inline(always)]
    pub fn region_closed(cpu: &Cpu, pool_entry: u32) -> bool {
        cpu.tail.jit.page[pool_entry as usize & POOL_MASK] & PAGE_CLOSED != 0
    }

    #[inline(always)]
    pub fn zero_word_address(cpu: &Cpu) -> u64 {
        core::ptr::from_ref(&cpu.tail.jit.zero).addr() as u64
    }
}

#[inline(always)]
#[must_use]
pub fn module_irq_pointer(cpu: &Cpu) -> u64 {
    if cpu.head.irq_pending != 0 { cpu.head.irq_pending } else { state::zero_word_address(cpu) }
}

#[inline(always)]
#[must_use]
pub fn block_state(cpu: &Cpu, block: usize) -> u32 {
    cpu.block(block).state()
}

#[inline(always)]
#[must_use]
pub fn slot_index(cpu: &Cpu, block: usize) -> u32 {
    block_state(cpu, block) & SLOT_MASK
}

#[inline(always)]
pub fn ready<J: JitPolicy>(jit: &mut J, cpu: &mut Cpu, block: usize) -> Go {
    let ninsn = u32::from(cpu.block(block).ninsn);
    let st = block_state(cpu, block);
    if st >= COMPILED {
        return Go::Compiled;
    }
    if st == NEVER {
        return Go::Interp;
    }
    if st > ninsn {
        cpu.block_mut(block).set_state(st - ninsn);
        return Go::Interp;
    }
    if jit.acquire(cpu, block) {
        return Go::Again;
    }
    if block_state(cpu, block) >= COMPILED { Go::Compiled } else { Go::Interp }
}

#[inline(never)]
pub fn enter<J: JitPolicy>(
    jit: &mut J,
    cpu: &mut Cpu,
    regs: &mut Registers,
    block: usize,
    (irqp, jl): (u64, u64),
    probe_missed: bool,
) -> u64 {
    let st = block_state(cpu, block);
    let learn = probe_missed && st & ENTERED_BIT != 0;
    cpu.block_mut(block).set_state(st | REF_BIT | ENTERED_BIT);
    let address = cpu.block_address(block);
    let pool_entry = st & SLOT_MASK;
    state::record_entry(cpu, address, pool_entry);
    let chained = if COUNTING || learn { jit.chain_index(cpu, pool_entry) } else { None };
    if let Some(index) = chained.filter(|_| learn) {
        cpu.remember_transfer(block, pool_entry, index);
    }
    let packed = jit.call_module(cpu, regs, ModuleCall { pool_entry, irqp, jl });
    if COUNTING && chained.is_some() && ModuleResult::of(packed).left_to_run() {
        state::record_chain_miss(cpu);
    }
    packed
}

#[inline(always)]
#[must_use]
pub fn landed_slot(cpu: &mut Cpu, entered: u32, last: usize) -> u32 {
    let slot = state::running_slot(cpu);
    if slot != entered {
        let st = block_state(cpu, last);
        if st >= COMPILED && st & SLOT_MASK == slot {
            cpu.block_mut(last).set_state(st | REF_BIT);
        }
    }
    slot
}

#[inline(always)]
#[must_use]
pub fn last_block(cpu: &Cpu) -> usize {
    cpu.block_index_at(state::left_from(cpu))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Left {
    pub block: usize,
    pub resume: usize,
    pub retired: u64,
}

#[inline(always)]
#[must_use]
pub const fn return_class(code: u64) -> ModuleReturn {
    match code {
        CODE_DONE => ModuleReturn::Done,
        CODE_DONE_SIDE => ModuleReturn::DoneSide,
        CODE_DONE_STOP => ModuleReturn::Stop,
        _ => ModuleReturn::Side,
    }
}

#[inline(always)]
pub fn count_finished(cpu: &mut Cpu, code: u64, retired: u64) {
    state::record_return(cpu, return_class(code));
    state::record_module_insns(cpu, retired);
}

#[inline(always)]
pub fn handed_back(cpu: &mut Cpu) {
    state::record_handback(cpu);
}

#[inline(always)]
pub fn count_handed_back(cpu: &mut Cpu, left: Left) {
    state::record_module_insns(cpu, left.retired);
    let slot = first_op(cpu, cpu.block(left.block)) + left.resume;
    let kind = cpu.ops.slots.get(slot).map(|op| op.lo.to_le_bytes()[0]);
    if let Some(kind) = kind {
        state::record_handback_kind(cpu, kind);
    }
}

#[inline(always)]
pub fn note_exit<J: JitPolicy>(jit: &mut J, cpu: &mut Cpu, pool_entry: u32, block: usize) -> bool {
    let st = block_state(cpu, block);
    if st < COMPILED || st & SLOT_MASK == pool_entry {
        return false;
    }
    if state::region_closed(cpu, pool_entry) {
        return false;
    }
    jit.note_hot(cpu, pool_entry, block)
}

#[inline(always)]
pub fn loop_done(cpu: &mut Cpu, block: usize, passes: u64) {
    let st = block_state(cpu, block);
    if st != NEVER && st < COMPILED {
        let passes = u32::try_from(passes).unwrap_or(u32::MAX);
        cpu.block_mut(block).set_state(st.saturating_sub(passes).max(MIN_COUNTDOWN));
    }
}
