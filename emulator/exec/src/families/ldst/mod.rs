mod access;
mod atomic;
mod cases;
mod exclusive;
mod literal;
mod monitor;
mod pair;
mod single;

use kwemu_state::Exit;

use crate::context::Context;
use crate::error::MemoryFault;
use crate::memory::Memory;
use crate::route::Group;

pub use cases::{PATTERNS, PROFILE};

pub const GROUPS: &[Group] = &[Group::Ldst];

const EXCLUSIVE_MASK: u32 = 0x3f00_0000;
const EXCLUSIVE_VALUE: u32 = 0x0800_0000;
const LITERAL_MASK: u32 = 0x3b00_0000;
const LITERAL_VALUE: u32 = 0x1800_0000;
const PAIR_MASK: u32 = 0x3800_0000;
const PAIR_VALUE: u32 = 0x2800_0000;
const SINGLE_MASK: u32 = 0x3800_0000;
const SINGLE_VALUE: u32 = 0x3800_0000;

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, _group: Group, word: u32) -> Result<Exit, MemoryFault> {
    if word & EXCLUSIVE_MASK == EXCLUSIVE_VALUE {
        return exclusive::exec(cx, word);
    }
    if word & LITERAL_MASK == LITERAL_VALUE {
        return literal::exec(cx, word);
    }
    if word & PAIR_MASK == PAIR_VALUE {
        return pair::exec(cx, word);
    }
    if word & SINGLE_MASK == SINGLE_VALUE {
        return single::exec(cx, word);
    }
    Ok(cx.illegal(word))
}
