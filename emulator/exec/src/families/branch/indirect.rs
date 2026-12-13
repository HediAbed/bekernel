use kwemu_state::{Exit, INSTRUCTION_BYTES, LINK_REGISTER};
use kwemu_state::field::{Field, rn};

use crate::context::Context;
use crate::memory::Memory;

const FIXED_MASK: u32 = 0x001f_fc1f;
const FIXED_VALUE: u32 = 0x001f_0000;
const OPC: Field = Field::new(24, 21);
const OPC_BR: u32 = 0;
const OPC_BLR: u32 = 1;
const OPC_RET: u32 = 2;

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if word & FIXED_MASK != FIXED_VALUE {
        return cx.illegal(word);
    }
    let target = cx.regs.xr(rn(word));
    match OPC.get(word) {
        OPC_BR | OPC_RET => {}
        OPC_BLR => cx.regs.x[LINK_REGISTER] = cx.regs.pc.wrapping_add(INSTRUCTION_BYTES),
        _ => return cx.illegal(word),
    }
    cx.jump(target)
}
