mod add_sub;
mod carry;
mod cases;
mod conditional;
mod crc32;
mod logical;
mod one_source;
mod three_source;
mod two_source;

use kwemu_state::Exit;
use kwemu_state::field::{Bit, Field};

use crate::context::Context;
use crate::error::MemoryFault;
use crate::memory::Memory;
use crate::route::Group;

pub use cases::{PATTERNS, PROFILE};

pub const GROUPS: &[Group] = &[Group::DpReg];

const OP1: Bit = Bit::new(28);
const OP2: Field = Field::new(24, 21);
const OP2_HIGH: u32 = 0b1000;
const OP2_ADD_SUB_EXTENDED: u32 = 1;
const OP2_CARRY: u32 = 0b0000;
const OP2_COMPARE: u32 = 0b0010;
const OP2_SELECT: u32 = 0b0100;
const OP2_ONE_OR_TWO_SOURCE: u32 = 0b0110;
const CARRY_RESERVED: Field = Field::new(15, 10);
const ONE_SOURCE: Bit = Bit::new(30);

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, _group: Group, word: u32) -> Result<Exit, MemoryFault> {
    let op2 = OP2.get(word);
    Ok(if !OP1.is_set(word) {
        if op2 & OP2_HIGH == 0 {
            logical::exec(cx, word)
        } else if op2 & OP2_ADD_SUB_EXTENDED == 0 {
            add_sub::shifted(cx, word)
        } else {
            add_sub::extended(cx, word)
        }
    } else if op2 & OP2_HIGH != 0 {
        three_source::exec(cx, word)
    } else {
        match op2 {
            OP2_CARRY if CARRY_RESERVED.get(word) == 0 => carry::exec(cx, word),
            OP2_COMPARE => conditional::compare(cx, word),
            OP2_SELECT => conditional::select(cx, word),
            OP2_ONE_OR_TWO_SOURCE if ONE_SOURCE.is_set(word) => one_source::exec(cx, word),
            OP2_ONE_OR_TWO_SOURCE => two_source::exec(cx, word),
            _ => cx.illegal(word),
        }
    })
}
