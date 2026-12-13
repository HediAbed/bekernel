use kwemu_state::Exit;
use kwemu_state::field::{Bit, ra, rd, rm, rn};

use super::arith::{mul_add, negate};
use super::{FTYPE, FTYPE_DOUBLE, FTYPE_SINGLE, raise, read, write};
use crate::context::Context;
use crate::memory::Memory;
use crate::shared::fpu::{DOUBLE, Format, SINGLE};

const NEGATE_ADDEND_AND_PRODUCT: Bit = Bit::new(21);
const NEGATE_PRODUCT: Bit = Bit::new(15);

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
    let negate_addend = NEGATE_ADDEND_AND_PRODUCT.is_set(word);
    let mut addend = read(cx, format, ra(word));
    let mut first = read(cx, format, rn(word));
    let second = read(cx, format, rm(word));
    if negate_addend {
        addend = negate(format, addend);
    }
    if NEGATE_PRODUCT.is_set(word) != negate_addend {
        first = negate(format, first);
    }
    let mut flags = 0;
    let result = mul_add(format, addend, first, second, cx.regs.fpcr, &mut flags);
    write(cx, rd(word), result);
    raise(cx, flags);
    Exit::Next
}
