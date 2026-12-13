use kwemu_state::field::{Bit, Field, SF, low_word, rd, rn};
use kwemu_state::{Exit, Vector};

use super::arith::{FixedPoint, Rounding, fpcr_rounding, from_fixed, to_fixed};
use super::{FTYPE, raise, read, write};
use crate::context::Context;
use crate::memory::Memory;
use crate::shared::fpu::Format;

const SCALE: Field = Field::new(15, 10);
const FIXED_OPCODE: Field = Field::new(20, 16);
const RMODE: Field = Field::new(20, 19);
const OPCODE: Field = Field::new(18, 16);
const UNSIGNED: Bit = Bit::new(16);
const WIDE_WIDTH: u32 = 64;
const NARROW_WIDTH: u32 = 32;
const MIN_NARROW_SCALE: u32 = 32;
const FIXED_FROM_SIGNED: u32 = 0b00_010;
const FIXED_FROM_UNSIGNED: u32 = 0b00_011;
const FIXED_TO_SIGNED: u32 = 0b11_000;
const FIXED_TO_UNSIGNED: u32 = 0b11_001;
const TO_INTEGER_SIGNED: u32 = 0;
const TO_INTEGER_UNSIGNED: u32 = 1;
const FROM_INTEGER_SIGNED: u32 = 2;
const FROM_INTEGER_UNSIGNED: u32 = 3;
const TO_INTEGER_AWAY_SIGNED: u32 = 4;
const TO_INTEGER_AWAY_UNSIGNED: u32 = 5;
const RMODE_NEAREST_EVEN: u32 = 0;
const RMODE_PLUS_INFINITY: u32 = 1;
const RMODE_MINUS_INFINITY: u32 = 2;
const MOVE_FROM_SINGLE: u32 = 0b0_00_00;
const MOVE_FROM_DOUBLE: u32 = 0b1_01_00;
const MOVE_TOP_HALF: u32 = 0b1_10_01;
const MOVE_TO_GENERAL: u32 = 6;
const MOVE_KEY_SF: u32 = 4;
const MOVE_KEY_FTYPE: u32 = 2;

#[derive(Clone, Copy, Debug)]
struct Registers {
    destination: u32,
    source: u32,
}

fn registers(word: u32) -> Registers {
    Registers { destination: rd(word), source: rn(word) }
}

const fn width_of(wide: bool) -> u32 {
    if wide { WIDE_WIDTH } else { NARROW_WIDTH }
}

#[expect(clippy::inline_always)]
#[inline(always)]
fn to_integer<M: Memory>(
    cx: &mut Context<'_, M>,
    format: Format,
    wide: bool,
    registers: Registers,
    (target_fraction_bits, unsigned, rounding): (u32, bool, Rounding),
) -> Exit {
    let target = FixedPoint { width: width_of(wide), fraction_bits: target_fraction_bits, unsigned };
    let mut flags = 0;
    let operand = read(cx, format, registers.source);
    let result = to_fixed(format, operand, target, rounding, cx.regs.fpcr, &mut flags);
    cx.regs.set_x(registers.destination, result);
    raise(cx, flags);
    Exit::Next
}

#[expect(clippy::inline_always)]
#[inline(always)]
fn from_integer<M: Memory>(
    cx: &mut Context<'_, M>,
    format: Format,
    wide: bool,
    registers: Registers,
    (fraction_bits, unsigned): (u32, bool),
) -> Exit {
    let source = FixedPoint { width: width_of(wide), fraction_bits, unsigned };
    let mut flags = 0;
    let value = cx.regs.xr(registers.source);
    let fpcr = cx.regs.fpcr;
    let result = from_fixed(format, value, source, fpcr_rounding(fpcr), fpcr, &mut flags);
    write(cx, registers.destination, result);
    raise(cx, flags);
    Exit::Next
}

pub fn fixed_point<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    per_format!(cx, word, fixed_point_with())
}

#[expect(clippy::inline_always)]
#[inline(always)]
fn fixed_point_with<M: Memory>(cx: &mut Context<'_, M>, word: u32, format: Format) -> Exit {
    let wide = SF.is_set(word);
    let scale = SCALE.get(word);
    if !wide && scale < MIN_NARROW_SCALE {
        return cx.illegal(word);
    }
    let fraction_bits = WIDE_WIDTH.wrapping_sub(scale);
    let unsigned = UNSIGNED.is_set(word);
    match FIXED_OPCODE.get(word) {
        FIXED_FROM_SIGNED | FIXED_FROM_UNSIGNED => {
            from_integer(cx, format, wide, registers(word), (fraction_bits, unsigned))
        }
        FIXED_TO_SIGNED | FIXED_TO_UNSIGNED => {
            to_integer(cx, format, wide, registers(word), (fraction_bits, unsigned, Rounding::Zero))
        }
        _ => cx.illegal(word),
    }
}

fn rounding_of(rmode: u32) -> Rounding {
    match rmode {
        RMODE_NEAREST_EVEN => Rounding::TieEven,
        RMODE_PLUS_INFINITY => Rounding::PosInf,
        RMODE_MINUS_INFINITY => Rounding::NegInf,
        _ => Rounding::Zero,
    }
}

fn move_to_general<M: Memory>(cx: &mut Context<'_, M>, key: u32, registers: Registers) -> bool {
    let vector = cx.regs.v[registers.source as usize];
    let value = match key {
        MOVE_FROM_SINGLE => u64::from(low_word(vector.low)),
        MOVE_FROM_DOUBLE => vector.low,
        MOVE_TOP_HALF => vector.high,
        _ => return false,
    };
    cx.regs.set_x(registers.destination, value);
    true
}

fn move_from_general<M: Memory>(cx: &mut Context<'_, M>, key: u32, registers: Registers) -> bool {
    let value = cx.regs.xr(registers.source);
    let target = registers.destination as usize;
    match key {
        MOVE_FROM_SINGLE => cx.regs.v[target] = Vector::new(u64::from(low_word(value)), 0),
        MOVE_FROM_DOUBLE => cx.regs.v[target] = Vector::new(value, 0),
        MOVE_TOP_HALF => cx.regs.v[target] = Vector::new(cx.regs.v[target].low, value),
        _ => return false,
    }
    true
}

fn move_general<M: Memory>(cx: &mut Context<'_, M>, word: u32, opcode: u32) -> Exit {
    let key = SF.value(word).wrapping_shl(MOVE_KEY_SF)
        | FTYPE.get(word).wrapping_shl(MOVE_KEY_FTYPE)
        | RMODE.get(word);
    let moved = if opcode == MOVE_TO_GENERAL {
        move_to_general(cx, key, registers(word))
    } else {
        move_from_general(cx, key, registers(word))
    };
    if moved { Exit::Next } else { cx.illegal(word) }
}

pub fn integer<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let opcode = OPCODE.get(word);
    if opcode > TO_INTEGER_AWAY_UNSIGNED {
        return move_general(cx, word, opcode);
    }
    per_format!(cx, word, integer_with())
}

#[expect(clippy::inline_always)]
#[inline(always)]
fn integer_with<M: Memory>(cx: &mut Context<'_, M>, word: u32, format: Format) -> Exit {
    let opcode = OPCODE.get(word);
    let wide = SF.is_set(word);
    let rmode = RMODE.get(word);
    let unsigned = UNSIGNED.is_set(word);
    match opcode {
        TO_INTEGER_SIGNED | TO_INTEGER_UNSIGNED => {
            to_integer(cx, format, wide, registers(word), (0, unsigned, rounding_of(rmode)))
        }
        FROM_INTEGER_SIGNED | FROM_INTEGER_UNSIGNED if rmode == 0 => {
            from_integer(cx, format, wide, registers(word), (0, opcode == FROM_INTEGER_UNSIGNED))
        }
        TO_INTEGER_AWAY_SIGNED | TO_INTEGER_AWAY_UNSIGNED if rmode == 0 => {
            to_integer(cx, format, wide, registers(word), (0, opcode == TO_INTEGER_AWAY_UNSIGNED, Rounding::TieAway))
        }
        _ => cx.illegal(word),
    }
}
