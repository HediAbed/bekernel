mod cases;
mod direct;
mod exception;
mod indirect;
mod maintenance;
pub mod registers;
mod system;

use kwemu_state::field::low_word;
use kwemu_state::{Exit, Hart, INSTRUCTION_BYTES, Registers};

use crate::context::Context;
use crate::error::MemoryFault;
use crate::memory::Memory;
use crate::route::Group;

pub use cases::{PATTERNS, PROFILE};

pub const GROUPS: &[Group] = &[Group::Branch];

const IMMEDIATE_MASK: u32 = 0x7c00_0000;
const IMMEDIATE_VALUE: u32 = 0x1400_0000;
const COMPARE_MASK: u32 = 0x7e00_0000;
const COMPARE_VALUE: u32 = 0x3400_0000;
const TEST_VALUE: u32 = 0x3600_0000;
const CONDITIONAL_MASK: u32 = 0xff00_0010;
const CONDITIONAL_VALUE: u32 = 0x5400_0000;
const EXCEPTION_MASK: u32 = 0xff00_0000;
const EXCEPTION_VALUE: u32 = 0xd400_0000;
const SYSTEM_MASK: u32 = 0xffc0_0000;
const SYSTEM_VALUE: u32 = 0xd500_0000;
const REGISTER_MASK: u32 = 0xfe00_0000;
const REGISTER_VALUE: u32 = 0xd600_0000;

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, _group: Group, word: u32) -> Result<Exit, MemoryFault> {
    if word & IMMEDIATE_MASK == IMMEDIATE_VALUE {
        return Ok(direct::immediate(cx, word));
    }
    if word & COMPARE_MASK == COMPARE_VALUE {
        return Ok(direct::compare(cx, word));
    }
    if word & COMPARE_MASK == TEST_VALUE {
        return Ok(direct::test(cx, word));
    }
    if word & CONDITIONAL_MASK == CONDITIONAL_VALUE {
        return Ok(direct::conditional(cx, word));
    }
    if word & EXCEPTION_MASK == EXCEPTION_VALUE {
        return Ok(exception::exec(cx, word));
    }
    if word & SYSTEM_MASK == SYSTEM_VALUE {
        return system::exec(cx, word);
    }
    if word & REGISTER_MASK == REGISTER_VALUE {
        return Ok(indirect::exec(cx, word));
    }
    Ok(cx.illegal(word))
}

pub fn finish_counter(regs: &mut Registers, hart: &Hart, now: u64) {
    regs.set_x(low_word(hart.trap_value), now);
    regs.pc = regs.pc.wrapping_add(INSTRUCTION_BYTES);
}
