use kwemu_interp::coherence::{EpochCell, MULTI_CPU};
use kwemu_mmu::abi::LinearMemory;
use kwemu_mmu::arena::reset_cache;
use kwemu_mmu::{CompiledCode, Cpu, Host, Mmu};
use kwemu_state::isa::IMPLEMENTED;
use kwemu_state::layout::values;
use kwemu_state::{Access, Hart};

use crate::abi::Parts;
use crate::program::Program;
use crate::rng::Rng;
use crate::space::{
    CODE_OFFSET, DATA_BYTES, DATA_OFFSET, DATA_PAGES, GUEST_BYTES, GUEST_OFFSET, IRQ_OFFSET, data_page,
    install_tables,
};

const FIRST_GENERATION: u64 = 1;
const NURSERY_OPS: u64 = (values::OP_SLOTS - values::TEN_DEFAULT) as u64;
const RING_MASK: u64 = values::TEN_DEFAULT as u64 - 1;
const WORD_BYTES: usize = 4;
const FILL_STRIDE: usize = 8;

pub fn start_cpu<J: CompiledCode>(jit: &mut J, epoch: &EpochCell, cpu: &mut Cpu) {
    cpu.hart = Hart::new();
    cpu.front.generation = FIRST_GENERATION;
    cpu.front.nursery = NURSERY_OPS;
    cpu.front.ten_mask = RING_MASK;
    cpu.tail.chain.reset();
    cpu.flush_all();
    reset_cache(jit, cpu);
    cpu.tail.a64.isa = IMPLEMENTED;
    if MULTI_CPU {
        cpu.tail.a64.seen_epoch = LinearMemory.read_epoch(epoch.address());
        cpu.tail.a64.epoch_pointer = epoch.address();
    }
}

fn ram_address(ram: &[u8]) -> u64 {
    ram.as_ptr().expose_provenance() as u64
}

fn write_code(ram: &mut [u8], code: &[u32]) {
    for (index, word) in code.iter().enumerate() {
        let at = CODE_OFFSET + index * WORD_BYTES;
        ram[at..at + WORD_BYTES].copy_from_slice(&word.to_le_bytes());
    }
}

fn fill_data(ram: &mut [u8], seed: u64) {
    let mut rng = Rng::new(seed);
    let (chunks, _) = ram[DATA_OFFSET..DATA_OFFSET + DATA_BYTES].as_chunks_mut::<FILL_STRIDE>();
    for chunk in chunks {
        *chunk = rng.next_u64().to_le_bytes();
    }
}

pub fn install(parts: &mut Parts<'_>, program: &Program) {
    let host = ram_address(parts.ram);
    parts.cpu.head.phys_base = host;
    parts.cpu.head.pgd = 0;
    parts.cpu.head.irq_pending = host + IRQ_OFFSET as u64;
    install_tables(parts.ram, &program.space);
    write_code(parts.ram, &program.code);
    fill_data(parts.ram, program.data_seed);
    *parts.regs = program.registers;
}

pub fn warm_tlb(cpu: &mut Cpu) {
    let mut host = LinearMemory;
    let mut mmu = Mmu::of(cpu, &mut host);
    for page in 0..DATA_PAGES {
        let va = data_page(page);
        let _ = mmu.translate(va, Access::Read);
        let _ = mmu.translate(va, Access::Write);
    }
}

pub fn set_interrupt(ram: &mut [u8], raised: bool) {
    ram[IRQ_OFFSET..IRQ_OFFSET + WORD_BYTES].copy_from_slice(&u32::from(raised).to_le_bytes());
}

#[must_use]
pub fn guest_memory(ram: &[u8]) -> &[u8] {
    &ram[GUEST_OFFSET..GUEST_OFFSET + GUEST_BYTES]
}
