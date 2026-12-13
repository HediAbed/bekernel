use kwemu_state::{Exit, INSTRUCTION_BYTES, LINK_REGISTER};
use kwemu_state::field::{Bit, Field, SF, rd, sign_extend};
use kwemu_state::flags::condition_holds;

use crate::context::Context;
use crate::memory::Memory;

const IMM26: Field = Field::new(25, 0);
const IMM26_BITS: u32 = 28;
const IMM19: Field = Field::new(23, 5);
const IMM19_BITS: u32 = 21;
const IMM14: Field = Field::new(18, 5);
const IMM14_BITS: u32 = 16;
const LINK: Bit = Bit::new(31);
const NON_ZERO: Bit = Bit::new(24);
const BIT_NUMBER_LOW: Field = Field::new(23, 19);
const BIT_NUMBER_HIGH: Bit = Bit::new(31);
const BIT_NUMBER_HIGH_SHIFT: u32 = 5;
const CONDITION: Field = Field::new(3, 0);
const INSTRUCTION_ALIGNMENT_BITS: u32 = 2;

fn offset(field: u32, width: u32) -> u64 {
    sign_extend(u64::from(field).wrapping_shl(INSTRUCTION_ALIGNMENT_BITS), width)
}

pub fn immediate<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let displacement = offset(IMM26.get(word), IMM26_BITS);
    if LINK.is_set(word) {
        cx.regs.x[LINK_REGISTER] = cx.regs.pc.wrapping_add(INSTRUCTION_BYTES);
    }
    cx.jump(cx.regs.pc.wrapping_add(displacement))
}

pub fn compare<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let value = cx.regs.reg(SF.is_set(word), rd(word));
    if (value == 0) == NON_ZERO.is_set(word) {
        return Exit::Next;
    }
    cx.jump(cx.regs.pc.wrapping_add(offset(IMM19.get(word), IMM19_BITS)))
}

pub fn test<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let number = BIT_NUMBER_HIGH.value(word).wrapping_shl(BIT_NUMBER_HIGH_SHIFT) | BIT_NUMBER_LOW.get(word);
    let set = cx.regs.xr(rd(word)).wrapping_shr(number) & 1 != 0;
    if set != NON_ZERO.is_set(word) {
        return Exit::Next;
    }
    cx.jump(cx.regs.pc.wrapping_add(offset(IMM14.get(word), IMM14_BITS)))
}

pub fn conditional<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if !condition_holds(cx.regs.nzcv, CONDITION.get(word)) {
        return Exit::Next;
    }
    cx.jump(cx.regs.pc.wrapping_add(offset(IMM19.get(word), IMM19_BITS)))
}
