use kwemu_state::Exit;
use kwemu_state::field::{Bit, Field, OPC, SF, DOUBLE_WORD_BITS, WORD_BITS, rd, rn};
use kwemu_state::arith::nz_logic;
use kwemu_state::operand::decode_bit_masks;

use crate::context::Context;
use crate::memory::Memory;

const N: Bit = Bit::new(22);
const IMMR: Field = Field::new(21, 16);
const IMMS: Field = Field::new(15, 10);
const OPC_AND: u32 = 0;
const OPC_ORR: u32 = 1;
const OPC_ANDS: u32 = 3;

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let wide = SF.is_set(word);
    let n = N.value(word);
    if !wide && n == 1 {
        return cx.illegal(word);
    }
    let datasize = if wide { DOUBLE_WORD_BITS } else { WORD_BITS };
    let Some(masks) = decode_bit_masks(n, IMMS.get(word), IMMR.get(word), true, datasize) else {
        return cx.illegal(word);
    };
    let operand = cx.regs.reg(wide, rn(word));
    let opc = OPC.get(word);
    let result = match opc {
        OPC_AND | OPC_ANDS => operand & masks.wmask,
        OPC_ORR => operand | masks.wmask,
        _ => operand ^ masks.wmask,
    };
    if opc == OPC_ANDS {
        cx.regs.nzcv = nz_logic(wide, result);
        cx.regs.set_r(wide, rd(word), result);
    } else {
        cx.regs.set_r_sp(wide, rd(word), result);
    }
    Exit::Next
}
