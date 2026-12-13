use kwemu_state::Exit;
use kwemu_state::arith::{clz, cls, rbit, rev16, rev32, rev64};
use kwemu_state::field::{Bit, Field, SF, rd, rn};

use crate::context::Context;
use crate::memory::Memory;

const SET_FLAGS: Bit = Bit::new(29);
const OPCODE2: Field = Field::new(20, 16);
const OPCODE: Field = Field::new(15, 10);
const RBIT: u32 = 0;
const REV16: u32 = 1;
const REV32: u32 = 2;
const REV64: u32 = 3;
const CLZ: u32 = 4;
const CLS: u32 = 5;

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let wide = SF.is_set(word);
    if SET_FLAGS.is_set(word) || OPCODE2.get(word) != 0 {
        return cx.illegal(word);
    }
    let a = cx.regs.reg(wide, rn(word));
    let result = match OPCODE.get(word) {
        RBIT => rbit(wide, a),
        REV16 => rev16(wide, a),
        REV32 => rev32(wide, a),
        REV64 if wide => rev64(a),
        CLZ => clz(wide, a),
        CLS => cls(wide, a),
        _ => return cx.illegal(word),
    };
    cx.regs.set_r(wide, rd(word), result);
    Exit::Next
}
