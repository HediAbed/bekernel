use kwemu_state::Exit;
use kwemu_state::field::{Bit, Field, rm, rn};
use kwemu_state::flags::{NZCV_SHIFT, condition_holds};

use super::arith::compare;
use super::{raise, read};
use crate::context::Context;
use crate::memory::Memory;
use crate::shared::fpu::Format;

const RESERVED_OP: Field = Field::new(15, 14);
const RESERVED_LOW: Field = Field::new(2, 0);
const AGAINST_ZERO: Bit = Bit::new(3);
const SIGNAL: Bit = Bit::new(4);
const CONDITION: Field = Field::new(15, 12);
const NZCV: Field = Field::new(3, 0);

fn set_compare<M: Memory>(cx: &mut Context<'_, M>, format: Format, operands: (u64, u64), signal: bool) {
    let mut flags = 0;
    cx.regs.nzcv = compare(format, operands.0, operands.1, signal, cx.regs.fpcr, &mut flags);
    raise(cx, flags);
}

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if RESERVED_OP.get(word) != 0 || RESERVED_LOW.get(word) != 0 {
        return cx.illegal(word);
    }
    per_format!(cx, word, compare_registers())
}

#[expect(clippy::inline_always)]
#[inline(always)]
fn compare_registers<M: Memory>(cx: &mut Context<'_, M>, word: u32, format: Format) -> Exit {
    let first = read(cx, format, rn(word));
    let second = if AGAINST_ZERO.is_set(word) { 0 } else { read(cx, format, rm(word)) };
    set_compare(cx, format, (first, second), SIGNAL.is_set(word));
    Exit::Next
}

pub fn conditional<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    per_format!(cx, word, conditional_compare())
}

#[expect(clippy::inline_always)]
#[inline(always)]
fn conditional_compare<M: Memory>(cx: &mut Context<'_, M>, word: u32, format: Format) -> Exit {
    if !condition_holds(cx.regs.nzcv, CONDITION.get(word)) {
        cx.regs.nzcv = NZCV.get(word).wrapping_shl(NZCV_SHIFT);
        return Exit::Next;
    }
    let first = read(cx, format, rn(word));
    let second = read(cx, format, rm(word));
    set_compare(cx, format, (first, second), SIGNAL.is_set(word));
    Exit::Next
}
