use kwemu_state::field::{Field, rd, rn};
use kwemu_state::{Exit, Feature};

use super::{set_vector, vector};
use crate::context::Context;
use crate::memory::Memory;
use crate::shared::aes::{aesd, aese, inverse_mix_columns, mix_columns};

const SIZE: Field = Field::new(23, 22);
const OPCODE: Field = Field::new(16, 12);
const OPCODE_AESE: u32 = 0b0_0100;
const OPCODE_AESD: u32 = 0b0_0101;
const OPCODE_AESMC: u32 = 0b0_0110;
const OPCODE_AESIMC: u32 = 0b0_0111;

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if SIZE.get(word) != 0 || !cx.isa().has(Feature::Aes) {
        return cx.illegal(word);
    }
    let destination = rd(word);
    let source = rn(word);
    let result = match OPCODE.get(word) {
        OPCODE_AESE => aese(vector(cx.regs, destination), vector(cx.regs, source)),
        OPCODE_AESD => aesd(vector(cx.regs, destination), vector(cx.regs, source)),
        OPCODE_AESMC => mix_columns(vector(cx.regs, source)),
        OPCODE_AESIMC => inverse_mix_columns(vector(cx.regs, source)),
        _ => return cx.illegal(word),
    };
    set_vector(cx.regs, destination, result);
    Exit::Next
}
