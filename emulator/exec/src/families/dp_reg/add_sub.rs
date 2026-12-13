use kwemu_state::Exit;
use kwemu_state::field::{Field, SUBTRACT, SETS_FLAGS, SF, WORD_BITS, rd, rm, rn};
use kwemu_state::arith::{add_sub, extend_reg, shift_reg};

use crate::context::Context;
use crate::memory::Memory;

const SHIFT_TYPE: Field = Field::new(23, 22);
const AMOUNT: Field = Field::new(15, 10);
const SHIFT_TYPE_RESERVED: u32 = 3;
const OPTION: Field = Field::new(15, 13);
const EXTEND_SHIFT: Field = Field::new(12, 10);
const MAX_EXTEND_SHIFT: u32 = 4;

pub fn shifted<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let wide = SF.is_set(word);
    let kind = SHIFT_TYPE.get(word);
    let amount = AMOUNT.get(word);
    if kind == SHIFT_TYPE_RESERVED || (!wide && amount >= WORD_BITS) {
        return cx.illegal(word);
    }
    let b = shift_reg(wide, cx.regs.reg(wide, rm(word)), kind, amount);
    let a = cx.regs.reg(wide, rn(word));
    finish(cx, word, (a, b), false)
}

pub fn extended<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let shift = EXTEND_SHIFT.get(word);
    if SHIFT_TYPE.get(word) != 0 || shift > MAX_EXTEND_SHIFT {
        return cx.illegal(word);
    }
    let b = extend_reg(cx.regs.xr(rm(word)), OPTION.get(word), shift);
    let a = cx.regs.reg_sp(SF.is_set(word), rn(word));
    finish(cx, word, (a, b), true)
}

fn finish<M: Memory>(cx: &mut Context<'_, M>, word: u32, (a, b): (u64, u64), stack_destination: bool) -> Exit {
    let wide = SF.is_set(word);
    let result = add_sub(wide, a, b, SUBTRACT.is_set(word));
    if SETS_FLAGS.is_set(word) {
        cx.regs.nzcv = result.nzcv;
        cx.regs.set_r(wide, rd(word), result.result);
    } else if stack_destination {
        cx.regs.set_r_sp(wide, rd(word), result.result);
    } else {
        cx.regs.set_r(wide, rd(word), result.result);
    }
    Exit::Next
}
