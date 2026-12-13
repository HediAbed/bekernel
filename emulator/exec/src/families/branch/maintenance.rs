use kwemu_state::Access;

use crate::context::Context;
use crate::error::MemoryFault;
use crate::memory::{Memory, Size};

pub const ZERO_BLOCK_BYTES: u64 = 64;
const ZERO_STRIDE: u64 = 8;

pub fn zero_block<M: Memory>(cx: &mut Context<'_, M>, address: u64) -> Result<(), MemoryFault> {
    let base = address & !ZERO_BLOCK_BYTES.wrapping_sub(1);
    cx.probe_write(base, ZERO_BLOCK_BYTES)?;
    let mut offset = 0;
    while offset < ZERO_BLOCK_BYTES {
        cx.store(base.wrapping_add(offset), Size::Double, 0)?;
        offset = offset.wrapping_add(ZERO_STRIDE);
    }
    Ok(())
}

pub fn probe_read<M: Memory>(cx: &mut Context<'_, M>, address: u64) -> Result<(), MemoryFault> {
    cx.memory.probe(address, Access::Read)
}

pub fn invalidate_instruction<M: Memory>(cx: &mut Context<'_, M>, address: u64) {
    cx.memory.invalidate_code(address);
}
