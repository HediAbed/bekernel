mod add_sub;
mod bitfield;
mod cases;
mod extract;
mod logical;
mod move_wide;
mod pc_relative;

use kwemu_state::Exit;
use kwemu_state::field::Field;

use crate::context::Context;
use crate::error::MemoryFault;
use crate::memory::Memory;
use crate::route::Group;

pub use cases::{PATTERNS, PROFILE};

pub const GROUPS: &[Group] = &[Group::DpImm];

const OP_GROUP: Field = Field::new(25, 23);
const PC_RELATIVE_A: u32 = 0b000;
const PC_RELATIVE_B: u32 = 0b001;
const ADD_SUB: u32 = 0b010;
const LOGICAL: u32 = 0b100;
const MOVE_WIDE: u32 = 0b101;
const BITFIELD: u32 = 0b110;
const EXTRACT: u32 = 0b111;

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, _group: Group, word: u32) -> Result<Exit, MemoryFault> {
    Ok(match OP_GROUP.get(word) {
        PC_RELATIVE_A | PC_RELATIVE_B => pc_relative::exec(cx, word),
        ADD_SUB => add_sub::exec(cx, word),
        LOGICAL => logical::exec(cx, word),
        MOVE_WIDE => move_wide::exec(cx, word),
        BITFIELD => bitfield::exec(cx, word),
        EXTRACT => extract::exec(cx, word),
        _ => cx.illegal(word),
    })
}
