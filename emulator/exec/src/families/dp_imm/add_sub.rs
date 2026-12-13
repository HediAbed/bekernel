use kwemu_state::Exit;
use kwemu_state::field::{Bit, Field, SUBTRACT, SETS_FLAGS, SF, rd, rn};
use kwemu_state::arith::add_sub;

use crate::context::Context;
use crate::memory::Memory;

const IMM12: Field = Field::new(21, 10);
const SHIFT: Bit = Bit::new(22);
const SHIFT_BITS: u32 = 12;

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let wide = SF.is_set(word);
    let mut imm = u64::from(IMM12.get(word));
    if SHIFT.is_set(word) {
        imm = imm.wrapping_shl(SHIFT_BITS);
    }
    let operand = cx.regs.reg_sp(wide, rn(word));
    let result = add_sub(wide, operand, imm, SUBTRACT.is_set(word));
    if SETS_FLAGS.is_set(word) {
        cx.regs.nzcv = result.nzcv;
        cx.regs.set_r(wide, rd(word), result.result);
    } else {
        cx.regs.set_r_sp(wide, rd(word), result.result);
    }
    Exit::Next
}
