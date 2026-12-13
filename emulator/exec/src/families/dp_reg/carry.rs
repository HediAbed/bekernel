use kwemu_state::Exit;
use kwemu_state::field::{SUBTRACT, SETS_FLAGS, SF, rd, rm, rn};
use kwemu_state::arith::add_with_carry;
use kwemu_state::flags::C;

use crate::context::Context;
use crate::memory::Memory;

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let wide = SF.is_set(word);
    let a = cx.regs.reg(wide, rn(word));
    let mut b = cx.regs.reg(wide, rm(word));
    if SUBTRACT.is_set(word) {
        b = !b;
    }
    let result = add_with_carry(wide, a, b, cx.regs.nzcv & C != 0);
    if SETS_FLAGS.is_set(word) {
        cx.regs.nzcv = result.nzcv;
    }
    cx.regs.set_r(wide, rd(word), result.result);
    Exit::Next
}
