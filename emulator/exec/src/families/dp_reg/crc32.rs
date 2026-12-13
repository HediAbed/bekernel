use kwemu_state::Exit;
use kwemu_state::Feature;
use kwemu_state::field::{Bit, Field, SF, rd, rm, rn};

use crate::context::Context;
use crate::memory::Memory;
use crate::shared::crc32::{Polynomial, SIZE_DOUBLE, update};

const SIZE: Field = Field::new(11, 10);
const MARKER: Field = Field::new(15, 13);
const CASTAGNOLI: Bit = Bit::new(12);
const MARKER_VALUE: u32 = 0b010;

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let size = SIZE.get(word);
    let wide = SF.is_set(word);
    if MARKER.get(word) != MARKER_VALUE || wide != (size == SIZE_DOUBLE) || !cx.isa().has(Feature::Crc32) {
        return cx.illegal(word);
    }
    let accumulator = cx.regs.wr(rn(word));
    let value = cx.regs.xr(rm(word));
    let polynomial = if CASTAGNOLI.is_set(word) { Polynomial::Castagnoli } else { Polynomial::Crc32 };
    cx.regs.set_r(false, rd(word), u64::from(update(polynomial, accumulator, value, size)));
    Exit::Next
}
