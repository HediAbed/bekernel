use kwemu_state::Exit;
use kwemu_state::field::{Bit, Field, OPC, SF, WORD_BITS, rd, rm, rn};
use kwemu_state::arith::{nz_logic, shift_reg};

use crate::context::Context;
use crate::memory::Memory;

const AMOUNT: Field = Field::new(15, 10);
const SHIFT_TYPE: Field = Field::new(23, 22);
const INVERT: Bit = Bit::new(21);
const OPC_AND: u32 = 0;
const OPC_ORR: u32 = 1;
const OPC_ANDS: u32 = 3;

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let wide = SF.is_set(word);
    let amount = AMOUNT.get(word);
    if !wide && amount >= WORD_BITS {
        return cx.illegal(word);
    }
    let a = cx.regs.reg(wide, rn(word));
    let mut b = shift_reg(wide, cx.regs.reg(wide, rm(word)), SHIFT_TYPE.get(word), amount);
    if INVERT.is_set(word) {
        b = !b;
    }
    let opc = OPC.get(word);
    let result = match opc {
        OPC_AND | OPC_ANDS => a & b,
        OPC_ORR => a | b,
        _ => a ^ b,
    };
    if opc == OPC_ANDS {
        cx.regs.nzcv = nz_logic(wide, result);
    }
    cx.regs.set_r(wide, rd(word), result);
    Exit::Next
}
