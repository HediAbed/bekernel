use kwemu_state::Exit;
use kwemu_state::field::{Bit, Field, rd, sign_extend};

use crate::context::Context;
use crate::memory::Memory;

const IMM_HIGH: Field = Field::new(23, 5);
const IMM_LOW: Field = Field::new(30, 29);
const PAGE: Bit = Bit::new(31);
const IMM_LOW_BITS: u32 = 2;
const IMM_BITS: u32 = 21;
const PAGE_SHIFT: u32 = 12;
const PAGE_MASK: u64 = (1 << PAGE_SHIFT) - 1;

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let imm = sign_extend(u64::from(IMM_HIGH.get(word).wrapping_shl(IMM_LOW_BITS) | IMM_LOW.get(word)), IMM_BITS);
    let pc = cx.regs.pc;
    let value = if PAGE.is_set(word) {
        (pc & !PAGE_MASK).wrapping_add(imm.wrapping_shl(PAGE_SHIFT))
    } else {
        pc.wrapping_add(imm)
    };
    cx.regs.set_x(rd(word), value);
    Exit::Next
}
