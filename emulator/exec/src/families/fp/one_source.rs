use kwemu_state::Exit;
use kwemu_state::field::{Field, rd, rn};

use super::arith::{Rounding, abs, convert, fpcr_rounding, negate, round_int, sqrt};
use super::{FTYPE, raise, read, write};
use crate::context::Context;
use crate::memory::Memory;
use crate::shared::fpu::{DOUBLE, Format, HALF, SINGLE};

const OPCODE: Field = Field::new(20, 15);
const PRECISION_CONVERSION_MASK: u32 = 0b11_1100;
const PRECISION_CONVERSION: u32 = 0b00_0100;
const DESTINATION_TYPE_MASK: u32 = 0b11;
const MOVE: u32 = 0b00_0000;
const ABS: u32 = 0b00_0001;
const NEGATE: u32 = 0b00_0010;
const SQRT: u32 = 0b00_0011;
const ROUND_NEAREST_EVEN: u32 = 0b00_1000;
const ROUND_PLUS_INFINITY: u32 = 0b00_1001;
const ROUND_MINUS_INFINITY: u32 = 0b00_1010;
const ROUND_ZERO: u32 = 0b00_1011;
const ROUND_AWAY: u32 = 0b00_1100;
const ROUND_EXACT: u32 = 0b00_1110;
const ROUND_CURRENT: u32 = 0b00_1111;
const TYPE_SINGLE: u32 = 0;
const TYPE_DOUBLE: u32 = 1;
const TYPE_HALF: u32 = 3;

fn precision_format(code: u32) -> Option<Format> {
    match code {
        TYPE_SINGLE => Some(SINGLE),
        TYPE_DOUBLE => Some(DOUBLE),
        TYPE_HALF => Some(HALF),
        _ => None,
    }
}

fn precision_conversion<M: Memory>(cx: &mut Context<'_, M>, word: u32, opcode: u32) -> Exit {
    let from = precision_format(FTYPE.get(word));
    let to = precision_format(opcode & DESTINATION_TYPE_MASK);
    let (Some(from), Some(to)) = (from, to) else {
        return cx.illegal(word);
    };
    if from == to {
        return cx.illegal(word);
    }
    let fpcr = cx.regs.fpcr;
    let mut flags = 0;
    let operand = read(cx, from, rn(word));
    let result = convert(to, from, operand, fpcr_rounding(fpcr), fpcr, &mut flags);
    write(cx, rd(word), result);
    raise(cx, flags);
    Exit::Next
}

#[expect(clippy::inline_always)]
#[inline(always)]
fn compute(opcode: u32, format: Format, a: u64, fpcr: u32, flags: &mut u32) -> Option<u64> {
    let current = fpcr_rounding(fpcr);
    Some(match opcode {
        MOVE => a,
        ABS => abs(format, a),
        NEGATE => negate(format, a),
        SQRT => sqrt(format, a, fpcr, flags),
        ROUND_NEAREST_EVEN => round_int(format, a, Rounding::TieEven, false, fpcr, flags),
        ROUND_PLUS_INFINITY => round_int(format, a, Rounding::PosInf, false, fpcr, flags),
        ROUND_MINUS_INFINITY => round_int(format, a, Rounding::NegInf, false, fpcr, flags),
        ROUND_ZERO => round_int(format, a, Rounding::Zero, false, fpcr, flags),
        ROUND_AWAY => round_int(format, a, Rounding::TieAway, false, fpcr, flags),
        ROUND_EXACT => round_int(format, a, current, true, fpcr, flags),
        ROUND_CURRENT => round_int(format, a, current, false, fpcr, flags),
        _ => return None,
    })
}

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let opcode = OPCODE.get(word);
    if opcode & PRECISION_CONVERSION_MASK == PRECISION_CONVERSION {
        return precision_conversion(cx, word, opcode);
    }
    per_format!(cx, word, execute(opcode))
}

#[expect(clippy::inline_always)]
#[inline(always)]
fn execute<M: Memory>(cx: &mut Context<'_, M>, word: u32, format: Format, opcode: u32) -> Exit {
    let operand = read(cx, format, rn(word));
    let mut flags = 0;
    let Some(result) = compute(opcode, format, operand, cx.regs.fpcr, &mut flags) else {
        return cx.illegal(word);
    };
    write(cx, rd(word), result);
    raise(cx, flags);
    Exit::Next
}
