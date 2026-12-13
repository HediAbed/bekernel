use kwemu_state::Exit;
use kwemu_state::arith::{extr, width_shift};
use kwemu_state::field::{Bit, Field, OPC, SF, WORD_BITS, rd, rm, rn};

use crate::context::Context;
use crate::memory::Memory;

const LSB: Field = Field::new(15, 10);
const RESERVED: Bit = Bit::new(21);
const N: Bit = Bit::new(22);

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let wide = SF.is_set(word);
    let lsb = LSB.get(word);
    if OPC.get(word) != 0 || RESERVED.is_set(word) || N.is_set(word) != wide {
        return cx.illegal(word);
    }
    if !wide && lsb >= WORD_BITS {
        return cx.illegal(word);
    }
    let high = cx.regs.reg(wide, rn(word));
    let low = cx.regs.reg(wide, rm(word));
    cx.regs.set_r(wide, rd(word), extr(high, low, lsb, width_shift(wide)));
    Exit::Next
}
