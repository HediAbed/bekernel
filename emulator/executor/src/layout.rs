use core::mem::size_of;

use kwemu_interp::coherence::EpochCell;
use kwemu_mmu::Cpu;
use kwemu_state::Registers;

pub const PAGE_BYTES: usize = 4096;
pub const WASM_PAGE_BYTES: usize = 65_536;
const MEBIBYTE: usize = 1 << 20;
const IRQ_WORD_BYTES: usize = 4;

pub const CPU_OFFSET: usize = MEBIBYTE;
pub const REGISTERS_OFFSET: usize = round_up(CPU_OFFSET + size_of::<Cpu>(), PAGE_BYTES);
pub const EPOCH_OFFSET: usize = round_up(REGISTERS_OFFSET + size_of::<Registers>(), PAGE_BYTES);
pub const RAM_OFFSET: usize = round_up(EPOCH_OFFSET + size_of::<EpochCell>(), MEBIBYTE);
pub const RAM_BYTES: usize = MEBIBYTE;
pub const MEMORY_BYTES: usize = round_up(RAM_OFFSET + RAM_BYTES, WASM_PAGE_BYTES);
#[expect(clippy::cast_possible_truncation, reason = "the memory is a few mebibytes")]
pub const MEMORY_PAGES: u32 = (MEMORY_BYTES / WASM_PAGE_BYTES) as u32;
pub const IRQ_WORD_SIZE: usize = IRQ_WORD_BYTES;

const fn round_up(value: usize, unit: usize) -> usize {
    value.div_ceil(unit) * unit
}

const _: () = {
    assert!(MEMORY_BYTES < (1 << 32));
    assert!(MEMORY_PAGES as usize * WASM_PAGE_BYTES == MEMORY_BYTES);
};
