use std::cell::RefCell;
use std::rc::Rc;

use kwemu_decode::{Kind, Op};
use kwemu_interp::jit::{CODE_SIDE, JitPolicy, ModuleCall, ModuleResult, RESULT_LEFT_SHIFT, last_block};
use kwemu_jit::abi::ops_of;
use kwemu_jit::abi::{emit_indices, generics_for};
use kwemu_jit::dispatch::native_class;
use kwemu_jit::dispatch::{Generics, supported};
use kwemu_jit::host::{Emitted, Platform};
use kwemu_jit::module::CAP_SIMD;
use kwemu_jit::policy::Jit;
use kwemu_jit::pool::{POOL_MASK, Settings};
use kwemu_mmu::abi::LinearMemory;
use kwemu_mmu::{CompiledCode, Cpu, Host, Release};
use kwemu_state::Registers;
use kwemu_state::isa::Isa;

use crate::abi::address_of;
use crate::wasm::{FIRST_SLOT, GENERIC_SLOT, Observed, WasmSide};

#[derive(Clone, Debug)]
pub struct ExecPlatform {
    side: Rc<RefCell<WasmSide>>,
    caps: u32,
}

impl ExecPlatform {
    #[must_use]
    pub const fn new(side: Rc<RefCell<WasmSide>>, caps: u32) -> Self {
        Self { side, caps }
    }
}

fn slot_of(entry: usize) -> u32 {
    FIRST_SLOT + u32::try_from(entry & POOL_MASK).unwrap_or_default()
}

impl ExecPlatform {
    fn note_translated(&self, cpu: &Cpu, members: &[u32]) {
        let generics = self.generics(self.caps);
        let simd = self.caps & CAP_SIMD != 0;
        let mut side = self.side.borrow_mut();
        for member in members {
            let ops = ops_of(cpu, *member as usize).unwrap_or_default();
            for op in ops.iter().take_while(|op| supported(&generics, op)) {
                side.note_translated(label_of(op, simd));
            }
        }
    }
}

impl Platform for ExecPlatform {
    fn caps(&mut self) -> u32 {
        self.caps
    }

    fn compile(&mut self, cpu: &mut Cpu, length: usize, slot: u32, _flags: u32) -> bool {
        self.side.borrow_mut().install(slot, &cpu.tail.jit.buf[..length])
    }

    fn free(&mut self, slot: u32) {
        self.side.borrow_mut().release(slot);
    }

    fn table_slot(&self, entry: usize) -> u32 {
        slot_of(entry)
    }

    fn generics(&self, caps: u32) -> Generics {
        generics_for(caps, Isa(0), u64::from(GENERIC_SLOT))
    }

    fn emit(&mut self, cpu: &mut Cpu, members: &[u32], limit: &mut usize) -> Emitted {
        self.note_translated(cpu, members);
        emit_indices(cpu, members, limit, u64::from(GENERIC_SLOT))
    }

    fn read_irq(&self, address: u64) -> u32 {
        LinearMemory.read_irq(address)
    }
}

#[derive(Debug)]
pub struct Executor {
    jit: Jit<ExecPlatform>,
}

impl Executor {
    #[must_use]
    pub const fn new(platform: ExecPlatform) -> Self {
        Self { jit: Jit { platform } }
    }
}

impl Executor {
    pub fn init(&mut self, cpu: &mut Cpu, settings: Settings) {
        self.jit.init(cpu, settings);
    }

    #[must_use]
    pub fn take_observed(&self) -> Observed {
        self.jit.platform.side.borrow_mut().take_observed()
    }

    #[must_use]
    pub fn take_failures(&self) -> Vec<String> {
        self.jit.platform.side.borrow_mut().take_failures()
    }
}

fn names_its_block(cpu: &Cpu) -> bool {
    let slot = usize::try_from(cpu.tail.chain.cur_slot).unwrap_or(usize::MAX) & POOL_MASK;
    let named = u16::try_from(last_block(cpu) + 1).unwrap_or_default();
    cpu.tail.jit.members[slot].contains(&named)
}

fn executed_in_module(result: &ModuleResult, ninsn: (u64, u64), charged: i64) -> i64 {
    let (first, last) = ninsn;
    let count = |value: u64| value.cast_signed();
    if result.side_exit() {
        count(result.code - CODE_SIDE + 1) + charged
    } else if result.finished() {
        count(first) + charged
    } else {
        count(first) + charged - count(last - result.code)
    }
}

fn cause_of(cpu: &Cpu, code: u64) -> String {
    let block = last_block(cpu);
    let simd = cpu.tail.jit.caps & CAP_SIMD != 0;
    let Some(op) = ops_of(cpu, block).and_then(|ops| ops.get(usize::try_from(code).unwrap_or(usize::MAX)))
    else {
        return String::from("past the translated prefix");
    };
    label_of(op, simd)
}

fn label_of(op: &Op, simd: bool) -> String {
    if op.kind == Kind::Generic {
        format!("generic {:?}", native_class(op.aux(), op.imm, simd))
    } else {
        format!("{:?}", op.kind)
    }
}

impl Clone for Executor {
    fn clone(&self) -> Self {
        Self::new(self.jit.platform.clone())
    }
}

impl CompiledCode for Executor {
    fn drop_member(&mut self, cpu: &mut Cpu, block: usize, reason: Release) {
        self.jit.drop_member(cpu, block, reason);
    }

    fn release_all(&mut self, cpu: &mut Cpu) {
        self.jit.release_all(cpu);
    }
}

impl JitPolicy for Executor {
    const ENABLED: bool = true;

    fn acquire(&mut self, cpu: &mut Cpu, block: usize) -> bool {
        self.jit.acquire(cpu, block)
    }

    fn note_hot(&mut self, cpu: &mut Cpu, pool_entry: u32, block: usize) -> bool {
        self.jit.note_hot(cpu, pool_entry, block)
    }

    fn chain_index(&self, cpu: &Cpu, pool_entry: u32) -> Option<u32> {
        self.jit.chain_index(cpu, pool_entry)
    }

    fn call_module(&mut self, cpu: &mut Cpu, regs: &mut Registers, call: ModuleCall) -> u64 {
        let slot = slot_of(call.pool_entry as usize);
        let arguments = (
            address_of(regs).cast_signed(),
            address_of(cpu).cast_signed(),
            call.irqp.cast_signed(),
            call.jl.cast_signed(),
        );
        let first = last_block(cpu);
        let first_ninsn = u64::from(cpu.block(first).ninsn);
        let mut side = self.jit.platform.side.borrow_mut();
        let packed = side.call(slot, arguments).unwrap_or(call.jl << RESULT_LEFT_SHIFT);
        if !names_its_block(cpu) {
            side.fail(format!(
                "the module in slot {} returned from a block it does not hold",
                cpu.tail.chain.cur_slot
            ));
        }
        let result = ModuleResult::of(packed);
        let charged = call.jl.cast_signed().wrapping_sub(result.unspent.cast_signed());
        let last_ninsn = u64::from(cpu.block(last_block(cpu)).ninsn);
        let executed = executed_in_module(&result, (first_ninsn, last_ninsn), charged);
        side.note_retired(executed.max(0).cast_unsigned());
        if !result.finished() {
            side.note_handback(cause_of(cpu, result.code));
        }
        packed
    }
}
