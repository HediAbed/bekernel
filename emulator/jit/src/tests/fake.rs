use kwemu_state::isa::Isa;
use std::boxed::Box;
use std::collections::VecDeque;
use std::vec::Vec;

use kwemu_decode::{Op, SMP, decode};
use kwemu_mmu::abi::boxed_cpu;
use kwemu_mmu::table::exec_pair;
use kwemu_mmu::types::{Slot, XTlb};
use kwemu_mmu::{Block, Cpu};
use kwemu_state::layout::values::MEMBER_SHIFT;

use crate::dispatch::Generics;
use crate::host::{Emitted, Platform};
use crate::module::{CAP_AVAILABLE, CAP_TABLE};
use crate::policy::Jit;

pub const NURSERY: u64 = 1000;
pub const RING_MASK: u64 = 255;
pub const THRESHOLD: u32 = 100;
pub const GROW_PER_KIB: u32 = 4;
pub const GENERATION: u64 = 7;
pub const SLOT_BASE: u32 = 5000;
pub const NOP: u32 = 0xd503_201f;
pub const BRANCH_HERE: u32 = 0x1400_0000;
pub const BRANCH_ON: u32 = 0x1400_0100;
pub const PAGE: u64 = 0x40_0000;
pub const HOST_PAGE: u64 = 0x9000_0000;
const OP_BYTES: u64 = 4;
const LOW_BYTE: u64 = 0xff;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    Caps,
    Emit { members: Vec<u32>, limit: usize },
    Compile { length: usize, slot: u32, flags: u32 },
    Free { slot: u32 },
}

pub type Hook = Box<dyn FnMut(&mut Cpu)>;

pub struct Fake {
    pub caps: u32,
    pub calls: Vec<Call>,
    pub emits: VecDeque<Emitted>,
    pub refusals: VecDeque<bool>,
    pub irq: u32,
    pub on_compile: Option<Hook>,
    pub table_ok: bool,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            caps: CAP_AVAILABLE | CAP_TABLE,
            calls: Vec::new(),
            emits: VecDeque::new(),
            refusals: VecDeque::new(),
            irq: 0,
            on_compile: None,
            table_ok: true,
        }
    }
}

impl core::fmt::Debug for Fake {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Fake").field("calls", &self.calls).finish_non_exhaustive()
    }
}

impl Platform for Fake {
    fn caps(&mut self) -> u32 {
        self.calls.push(Call::Caps);
        self.caps
    }

    fn compile(&mut self, cpu: &mut Cpu, length: usize, slot: u32, flags: u32) -> bool {
        self.calls.push(Call::Compile { length, slot, flags });
        if let Some(hook) = self.on_compile.as_mut() {
            hook(cpu);
        }
        !self.refusals.pop_front().unwrap_or(false)
    }

    fn free(&mut self, slot: u32) {
        self.calls.push(Call::Free { slot });
    }

    fn table_slot(&self, entry: usize) -> u32 {
        SLOT_BASE + u32::try_from(entry).unwrap_or(0)
    }

    fn generics(&self, _caps: u32) -> Generics {
        Generics { simd: true, table_ok: self.table_ok, address: 0, isa: Isa(0) }
    }

    fn emit(&mut self, _cpu: &mut Cpu, members: &[u32], limit: &mut usize) -> Emitted {
        self.calls.push(Call::Emit { members: members.to_vec(), limit: *limit });
        self.emits.pop_front().unwrap_or(Emitted::Module(DEFAULT_LENGTH))
    }

    fn read_irq(&self, _address: u64) -> u32 {
        self.irq
    }
}

pub const DEFAULT_LENGTH: usize = 700;
pub const NO_CALLS: [Call; 0] = [];
pub const NO_SLOTS: [u32; 0] = [];

pub type FakeJit = Jit<Fake>;

pub fn jit() -> FakeJit {
    Jit { platform: Fake::default() }
}

impl FakeJit {
    pub fn calls(&mut self) -> Vec<Call> {
        core::mem::take(&mut self.platform.calls)
    }
}

pub fn cpu() -> Box<Cpu> {
    let mut cpu = boxed_cpu();
    cpu.front.nursery = NURSERY;
    cpu.front.ten_mask = RING_MASK;
    cpu.front.ten_head = NURSERY;
    cpu.front.ten_tail = NURSERY;
    cpu.tail.jit.caps = CAP_AVAILABLE | CAP_TABLE;
    cpu.tail.jit.threshold = THRESHOLD;
    cpu.tail.jit.region_max = 16;
    cpu.tail.jit.grow_threshold = GROW_PER_KIB;
    cpu
}

fn slot_of(op: &Op) -> Slot {
    let bytes = [op.kind as u8, op.a, op.b, op.c, op.d, op.e, op.f, op.g];
    Slot { lo: u64::from_le_bytes(bytes), hi: op.imm }
}

pub fn host_of(pc: u64) -> u64 {
    HOST_PAGE + (pc & !LOW_BYTE) % (1 << 20) + (pc & LOW_BYTE)
}

pub fn make_current(cpu: &mut Cpu, pc: u64) {
    let pair = exec_pair(pc);
    cpu.front.tlb_x[pair] = XTlb { tag: pc >> 12, add: 0, generation: GENERATION, flags: 0 };
}

pub fn place(cpu: &mut Cpu, index: usize, pc: u64, words: &[u32]) {
    let first = usize::try_from(cpu.front.ops_used).unwrap_or(0);
    for (position, word) in words.iter().enumerate() {
        let at = pc + OP_BYTES * u64::try_from(position).unwrap_or(0);
        cpu.ops.slots[first + position] = slot_of(&decode(*word, at, SMP).op);
    }
    let count = u16::try_from(words.len()).unwrap_or(0);
    cpu.front.ops_used += u64::from(count);
    assert!(cpu.front.ops_used < NURSERY);
    *cpu.block_mut(index) = Block {
        pc,
        tgen: GENERATION,
        host: host_of(pc),
        end_pc: pc + OP_BYTES * u64::from(count),
        op: u32::try_from(first).unwrap_or(0),
        n: count,
        ninsn: count,
        mask: 0,
        jx: kwemu_mmu::BlockState { st: cpu.tail.jit.threshold, hits: 0 },
    };
    make_current(cpu, pc);
}

pub fn block_at(cpu: &mut Cpu, pc: u64, words: &[u32]) -> usize {
    let index = kwemu_mmu::table::block_set(pc);
    place(cpu, index, pc, words);
    index
}

pub fn block_in_way(cpu: &mut Cpu, pc: u64, words: &[u32], way: usize) -> usize {
    let index = kwemu_mmu::table::block_set(pc) + way;
    place(cpu, index, pc, words);
    index
}

pub fn member_state(entry: u32, member: u32) -> u32 {
    kwemu_mmu::heat::COMPILED | (member << MEMBER_SHIFT) | entry
}

pub fn free_calls(calls: &[Call]) -> Vec<u32> {
    calls
        .iter()
        .filter_map(|call| match call {
            Call::Free { slot } => Some(*slot - SLOT_BASE),
            _ => None,
        })
        .collect()
}
