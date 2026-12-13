use kwemu_state::Exit;
use kwemu_state::arith::bitfield;
use kwemu_state::field::{Bit, Field, OPC, SF, WORD_BITS, rd, rn};

use crate::context::Context;
use crate::memory::Memory;

const N: Bit = Bit::new(22);
const IMMR: Field = Field::new(21, 16);
const IMMS: Field = Field::new(15, 10);
const OPC_RESERVED: u32 = 3;

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let wide = SF.is_set(word);
    let opc = OPC.get(word);
    let (rotation, stop) = (IMMR.get(word), IMMS.get(word));
    if opc == OPC_RESERVED || wide != N.is_set(word) {
        return cx.illegal(word);
    }
    if !wide && (rotation >= WORD_BITS || stop >= WORD_BITS) {
        return cx.illegal(word);
    }
    let destination = rd(word);
    let source = cx.regs.reg(wide, rn(word));
    let old = cx.regs.reg(wide, destination);
    let result = bitfield(wide, opc, (old, source), (rotation, stop));
    cx.regs.set_r(wide, destination, result);
    Exit::Next
}
