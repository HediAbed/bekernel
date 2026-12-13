use std::collections::VecDeque;

use kwemu_interp::jit::{CODE_DONE, CODE_SIDE, JitPolicy, ModuleCall, RESULT_LEFT_SHIFT};
use kwemu_mmu::heat::COMPILED;
use kwemu_mmu::{CompiledCode, Cpu, Release};
use kwemu_state::Registers;

pub enum Acquire {
    Compile(u32),
    Again,
    Reset(u32),
    Never,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unspent {
    All,
    Spent(u64),
}

pub type Effect = Box<dyn FnMut(&mut Cpu, &mut Registers)>;

pub struct Scripted {
    pub code: u64,
    pub unspent: Unspent,
    pub effect: Effect,
}

impl Scripted {
    pub fn done(next_pc: u64) -> Self {
        Self::with(CODE_DONE, Unspent::All, move |_, regs| regs.pc = next_pc)
    }

    pub fn hand_back(op: u64, effect: impl FnMut(&mut Cpu, &mut Registers) + 'static) -> Self {
        Self::with(op, Unspent::All, effect)
    }

    pub fn side(retired: u64, next_pc: u64) -> Self {
        Self::with(CODE_SIDE + retired - 1, Unspent::All, move |_, regs| regs.pc = next_pc)
    }

    pub fn with(code: u64, unspent: Unspent, effect: impl FnMut(&mut Cpu, &mut Registers) + 'static) -> Self {
        Self { code, unspent, effect: Box::new(effect) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    pub pool_entry: u32,
    pub irqp: u64,
    pub jl: u64,
    pub block: usize,
}

#[derive(Default)]
pub struct FakeJit {
    pub acquire_plan: VecDeque<Acquire>,
    pub acquired: Vec<usize>,
    pub states_seen: Vec<u32>,
    pub note_plan: VecDeque<bool>,
    pub noted: Vec<(u32, usize)>,
    pub modules: VecDeque<Scripted>,
    pub calls: Vec<Call>,
    pub chain: Option<u32>,
}

impl FakeJit {
    pub fn compiling(entry: u32) -> Self {
        let mut jit = Self::default();
        jit.acquire_plan.push_back(Acquire::Compile(entry));
        jit
    }
}

impl CompiledCode for FakeJit {
    fn drop_member(&mut self, _cpu: &mut Cpu, _block: usize, _reason: Release) {}

    fn release_all(&mut self, _cpu: &mut Cpu) {}
}

impl JitPolicy for FakeJit {
    const ENABLED: bool = true;

    fn acquire(&mut self, cpu: &mut Cpu, block: usize) -> bool {
        self.acquired.push(block);
        self.states_seen.push(cpu.block(block).jx.st);
        match self.acquire_plan.pop_front().unwrap_or(Acquire::Never) {
            Acquire::Compile(entry) => cpu.block_mut(block).jx.st = COMPILED | entry,
            Acquire::Again => return true,
            Acquire::Reset(countdown) => cpu.block_mut(block).jx.st = countdown,
            Acquire::Never => cpu.block_mut(block).jx.st = 0,
        }
        false
    }

    fn note_hot(&mut self, _cpu: &mut Cpu, pool_entry: u32, block: usize) -> bool {
        self.noted.push((pool_entry, block));
        self.note_plan.pop_front().unwrap_or(false)
    }

    fn chain_index(&self, _cpu: &Cpu, _pool_entry: u32) -> Option<u32> {
        self.chain
    }

    fn call_module(&mut self, cpu: &mut Cpu, regs: &mut Registers, call: ModuleCall) -> u64 {
        let block = cpu.block_index_at(cpu.tail.jit.cur);
        assert_eq!(regs.pc, cpu.block(block).pc, "x[32] holds the block's pc on entry to a module");
        self.calls.push(Call { pool_entry: call.pool_entry, irqp: call.irqp, jl: call.jl, block });
        let mut scripted = self.modules.pop_front().unwrap();
        (scripted.effect)(cpu, regs);
        let unspent = match scripted.unspent {
            Unspent::All => call.jl,
            Unspent::Spent(count) => call.jl - count,
        };
        unspent << RESULT_LEFT_SHIFT | scripted.code
    }
}
