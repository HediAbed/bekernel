use kwemu_state::Exit;
use kwemu_state::field::{Field, rd};

use super::arith::expand_immediate;
use super::{FTYPE, format_of, write};
use crate::context::Context;
use crate::memory::Memory;

const RESERVED: Field = Field::new(9, 5);
const IMM8: Field = Field::new(20, 13);

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let Some(format) = format_of(FTYPE.get(word)) else {
        return cx.illegal(word);
    };
    if RESERVED.get(word) != 0 {
        return cx.illegal(word);
    }
    write(cx, rd(word), expand_immediate(format, IMM8.get(word)));
    Exit::Next
}
