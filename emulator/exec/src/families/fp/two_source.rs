use kwemu_state::Exit;
use kwemu_state::field::{Field, rd, rm, rn};

use super::arith::{add, div, max, max_num, min, min_num, mul, negate, sub};
use super::{FTYPE, FTYPE_DOUBLE, FTYPE_SINGLE, raise, read, write};
use crate::context::Context;
use crate::memory::Memory;
use crate::shared::fpu::{DOUBLE, Format, SINGLE};

const OPCODE: Field = Field::new(15, 12);
const MUL: u32 = 0;
const DIV: u32 = 1;
const ADD: u32 = 2;
const SUB: u32 = 3;
const MAX: u32 = 4;
const MIN: u32 = 5;
const MAX_NUM: u32 = 6;
const MIN_NUM: u32 = 7;
const NEGATED_MUL: u32 = 8;

#[expect(clippy::inline_always)]
#[inline(always)]
fn compute(opcode: u32, format: Format, operands: (u64, u64), fpcr: u32, flags: &mut u32) -> Option<u64> {
    let (a, b) = operands;
    Some(match opcode {
        MUL => mul(format, a, b, fpcr, flags),
        DIV => div(format, a, b, fpcr, flags),
        ADD => add(format, a, b, fpcr, flags),
        SUB => sub(format, a, b, fpcr, flags),
        MAX => max(format, a, b, fpcr, flags),
        MIN => min(format, a, b, fpcr, flags),
        MAX_NUM => max_num(format, a, b, fpcr, flags),
        MIN_NUM => min_num(format, a, b, fpcr, flags),
        NEGATED_MUL => negate(format, mul(format, a, b, fpcr, flags)),
        _ => return None,
    })
}

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    match FTYPE.get(word) {
        FTYPE_SINGLE => execute(cx, word, SINGLE),
        FTYPE_DOUBLE => execute(cx, word, DOUBLE),
        _ => cx.illegal(word),
    }
}

#[expect(clippy::inline_always)]
#[inline(always)]
fn execute<M: Memory>(cx: &mut Context<'_, M>, word: u32, format: Format) -> Exit {
    let operands = (read(cx, format, rn(word)), read(cx, format, rm(word)));
    let mut flags = 0;
    let Some(result) = compute(OPCODE.get(word), format, operands, cx.regs.fpcr, &mut flags) else {
        return cx.illegal(word);
    };
    write(cx, rd(word), result);
    raise(cx, flags);
    Exit::Next
}
