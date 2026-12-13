use kwemu_state::Exit;
use kwemu_state::arith::{madd, maddl, smulh, umulh};
use kwemu_state::field::{Bit, Field, OPC, SF, ra, rd, rm, rn};

use crate::context::Context;
use crate::memory::Memory;

const OP31: Field = Field::new(23, 21);
const SUBTRACT: Bit = Bit::new(15);
const MADD: u32 = 0;
const SIGNED_LONG: u32 = 1;
const SIGNED_HIGH: u32 = 2;
const UNSIGNED_LONG: u32 = 5;
const UNSIGNED_HIGH: u32 = 6;

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let wide = SF.is_set(word);
    if OPC.get(word) != 0 {
        return cx.illegal(word);
    }
    let op31 = OP31.get(word);
    let subtract = SUBTRACT.is_set(word);
    let n = cx.regs.xr(rn(word));
    let m = cx.regs.xr(rm(word));
    let accumulator = cx.regs.xr(ra(word));
    let result = match op31 {
        MADD => madd(wide, accumulator, n, m, subtract),
        SIGNED_LONG | UNSIGNED_LONG if wide => maddl(accumulator, n, m, subtract, op31 == SIGNED_LONG),
        SIGNED_HIGH if wide && !subtract => smulh(n, m),
        UNSIGNED_HIGH if wide && !subtract => umulh(n, m),
        _ => return cx.illegal(word),
    };
    cx.regs.set_r(wide, rd(word), result);
    Exit::Next
}
