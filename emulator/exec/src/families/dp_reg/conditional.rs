use kwemu_state::Exit;
use kwemu_state::field::{Bit, Field, SUBTRACT, SETS_FLAGS, SF, rd, rm, rn};
use kwemu_state::arith::add_sub;
use kwemu_state::flags::{NZCV_SHIFT, condition_holds};

use crate::context::Context;
use crate::memory::Memory;

const CONDITION: Field = Field::new(15, 12);
const IMMEDIATE_FORM: Bit = Bit::new(11);
const RESERVED_HIGH: Bit = Bit::new(10);
const RESERVED_LOW: Bit = Bit::new(4);
const IMM5: Field = Field::new(20, 16);
const NZCV: Field = Field::new(3, 0);
const SELECT_RESERVED: Bit = Bit::new(11);
const SELECT_OP2: Bit = Bit::new(10);
const SELECT_PLAIN: u32 = 0;
const SELECT_INCREMENT: u32 = 1;
const SELECT_INVERT: u32 = 2;

pub fn compare<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if !SETS_FLAGS.is_set(word) || RESERVED_HIGH.is_set(word) || RESERVED_LOW.is_set(word) {
        return cx.illegal(word);
    }
    let wide = SF.is_set(word);
    if condition_holds(cx.regs.nzcv, CONDITION.get(word)) {
        let a = cx.regs.reg(wide, rn(word));
        let b = if IMMEDIATE_FORM.is_set(word) {
            u64::from(IMM5.get(word))
        } else {
            cx.regs.reg(wide, rm(word))
        };
        cx.regs.nzcv = add_sub(wide, a, b, SUBTRACT.is_set(word)).nzcv;
    } else {
        cx.regs.nzcv = NZCV.get(word).wrapping_shl(NZCV_SHIFT);
    }
    Exit::Next
}

pub fn select<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if SETS_FLAGS.is_set(word) || SELECT_RESERVED.is_set(word) {
        return cx.illegal(word);
    }
    let wide = SF.is_set(word);
    let result = if condition_holds(cx.regs.nzcv, CONDITION.get(word)) {
        cx.regs.reg(wide, rn(word))
    } else {
        let b = cx.regs.reg(wide, rm(word));
        match SUBTRACT.value(word).wrapping_shl(1) | SELECT_OP2.value(word) {
            SELECT_PLAIN => b,
            SELECT_INCREMENT => b.wrapping_add(1),
            SELECT_INVERT => !b,
            _ => 0_u64.wrapping_sub(b),
        }
    };
    cx.regs.set_r(wide, rd(word), result);
    Exit::Next
}
