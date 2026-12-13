mod arith;
mod cases;
mod element;
mod fp;
mod halves;
mod ldst;
mod lanes;
mod long;
pub mod movement;
mod shift;
mod swar;
#[cfg(test)]
mod samples;

use kwemu_state::Exit;

use crate::context::Context;
use crate::error::MemoryFault;
use crate::memory::Memory;
use crate::route::Group;

pub const GROUPS: &[Group] = &[Group::SimdLdst, Group::SimdMove, Group::SimdArith];

pub use cases::{PATTERNS, PROFILE};
pub use movement::{expand_modified_immediate, extract_bytes, permute_sized};

#[expect(clippy::inline_always)]
#[inline(always)]
pub fn exec<M: Memory>(cx: &mut Context<'_, M>, group: Group, word: u32) -> Result<Exit, MemoryFault> {
    match group {
        Group::SimdLdst => ldst::exec(cx, word),
        Group::SimdMove => Ok(movement::exec(cx, word)),
        _ => Ok(arith::exec(cx, word)),
    }
}
