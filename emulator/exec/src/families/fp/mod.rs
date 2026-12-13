macro_rules! per_format {
    ($cx:expr, $word:expr, $function:ident($($argument:expr),*)) => {
        match super::FTYPE.get($word) {
            super::FTYPE_SINGLE => $function($cx, $word, $crate::shared::fpu::SINGLE $(, $argument)*),
            super::FTYPE_DOUBLE => $function($cx, $word, $crate::shared::fpu::DOUBLE $(, $argument)*),
            _ => $cx.illegal($word),
        }
    };
}

pub mod arith;
mod cases;
mod compare;
mod convert;
mod edges;
mod immediate;
mod one_source;
mod select;
mod three_source;
mod two_source;

use kwemu_state::field::{Bit, Field, SF};
use kwemu_state::{Exit, Vector};

use crate::context::Context;
use crate::error::MemoryFault;
use crate::memory::Memory;
use crate::route::Group;
use crate::shared::fpu::{DOUBLE, Format, SINGLE};

pub use cases::{PATTERNS, PROFILE};

pub const GROUPS: &[Group] = &[Group::Fp];

const SET_FLAGS: Bit = Bit::new(29);
const THREE_SOURCE: Bit = Bit::new(24);
const FIXED_POINT_CONVERSION: Bit = Bit::new(21);
const FTYPE: Field = Field::new(23, 22);
const CONVERSION_RESERVED: Field = Field::new(15, 10);
const ONE_SOURCE_MARK: Field = Field::new(14, 10);
const COMPARE_MARK: Field = Field::new(13, 10);
const IMMEDIATE_MARK: Field = Field::new(12, 10);
const FORM: Field = Field::new(11, 10);
const ONE_SOURCE_VALUE: u32 = 0b10000;
const COMPARE_VALUE: u32 = 0b1000;
const IMMEDIATE_VALUE: u32 = 0b100;
const FORM_CONDITIONAL_COMPARE: u32 = 0b01;
const FORM_TWO_SOURCE: u32 = 0b10;
const FORM_SELECT: u32 = 0b11;
const FTYPE_SINGLE: u32 = 0;
const FTYPE_DOUBLE: u32 = 1;

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, _group: Group, word: u32) -> Result<Exit, MemoryFault> {
    Ok(dispatch(cx, word))
}

fn dispatch<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if SET_FLAGS.is_set(word) {
        return cx.illegal(word);
    }
    if !THREE_SOURCE.is_set(word) {
        if !FIXED_POINT_CONVERSION.is_set(word) {
            return convert::fixed_point(cx, word);
        }
        if CONVERSION_RESERVED.get(word) == 0 {
            return convert::integer(cx, word);
        }
    }
    if SF.is_set(word) {
        return cx.illegal(word);
    }
    if THREE_SOURCE.is_set(word) {
        return three_source::exec(cx, word);
    }
    if ONE_SOURCE_MARK.get(word) == ONE_SOURCE_VALUE {
        return one_source::exec(cx, word);
    }
    if COMPARE_MARK.get(word) == COMPARE_VALUE {
        return compare::exec(cx, word);
    }
    if IMMEDIATE_MARK.get(word) == IMMEDIATE_VALUE {
        return immediate::exec(cx, word);
    }
    match FORM.get(word) {
        FORM_CONDITIONAL_COMPARE => compare::conditional(cx, word),
        FORM_TWO_SOURCE => two_source::exec(cx, word),
        FORM_SELECT => select::exec(cx, word),
        _ => cx.illegal(word),
    }
}

fn format_of(ftype: u32) -> Option<Format> {
    match ftype {
        FTYPE_SINGLE => Some(SINGLE),
        FTYPE_DOUBLE => Some(DOUBLE),
        _ => None,
    }
}

fn read<M: Memory>(cx: &Context<'_, M>, format: Format, register: u32) -> u64 {
    cx.regs.v[register as usize].low & format.width_mask()
}

fn write<M: Memory>(cx: &mut Context<'_, M>, register: u32, value: u64) {
    cx.regs.v[register as usize] = Vector::new(value, 0);
}

fn raise<M: Memory>(cx: &mut Context<'_, M>, flags: u32) {
    cx.regs.fpsr |= flags;
}
