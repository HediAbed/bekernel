use kwemu_state::Exit;
use kwemu_state::field::{Field, rd, rm, rn};
use kwemu_state::flags::condition_holds;

use super::{FTYPE, format_of, read, write};
use crate::context::Context;
use crate::memory::Memory;

const CONDITION: Field = Field::new(15, 12);

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let Some(format) = format_of(FTYPE.get(word)) else {
        return cx.illegal(word);
    };
    let source = if condition_holds(cx.regs.nzcv, CONDITION.get(word)) { rn(word) } else { rm(word) };
    let value = read(cx, format, source);
    write(cx, rd(word), value);
    Exit::Next
}
