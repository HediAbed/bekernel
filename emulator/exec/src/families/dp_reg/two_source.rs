use kwemu_state::Exit;
use kwemu_state::arith::{sdiv, shift_reg, udiv};
use kwemu_state::field::{Bit, Field, SF, low_word, rd, rm, rn};

use super::crc32;
use crate::context::Context;
use crate::memory::Memory;

const SET_FLAGS: Bit = Bit::new(29);
const OPCODE: Field = Field::new(15, 10);
const SHIFT_KIND: Field = Field::new(11, 10);
const UDIV: u32 = 2;
const SDIV: u32 = 3;
const SHIFT_FIRST: u32 = 8;
const SHIFT_LAST: u32 = 11;
const CRC_FIRST: u32 = 16;
const CRC_LAST: u32 = 23;

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let wide = SF.is_set(word);
    if SET_FLAGS.is_set(word) {
        return cx.illegal(word);
    }
    let a = cx.regs.reg(wide, rn(word));
    let b = cx.regs.reg(wide, rm(word));
    let result = match OPCODE.get(word) {
        UDIV => udiv(wide, a, b),
        SDIV => sdiv(wide, a, b),
        SHIFT_FIRST..=SHIFT_LAST => shift_reg(wide, a, SHIFT_KIND.get(word), low_word(b)),
        CRC_FIRST..=CRC_LAST => return crc32::exec(cx, word),
        _ => return cx.illegal(word),
    };
    cx.regs.set_r(wide, rd(word), result);
    Exit::Next
}
