use kwemu_state::Exit;
use kwemu_state::field::{Field, OPC, SF, rd};
use kwemu_state::operand::HALF_MASK;

use crate::context::Context;
use crate::memory::Memory;

const HW: Field = Field::new(22, 21);
const IMM16: Field = Field::new(20, 5);
const HW_LIMIT_NARROW: u32 = 2;
const HW_SHIFT_BITS: u32 = 16;
const OPC_MOVN: u32 = 0;
const OPC_MOVZ: u32 = 2;
const OPC_MOVK: u32 = 3;

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let wide = SF.is_set(word);
    let hw = HW.get(word);
    if !wide && hw >= HW_LIMIT_NARROW {
        return cx.illegal(word);
    }
    let shift = hw.wrapping_mul(HW_SHIFT_BITS);
    let imm = u64::from(IMM16.get(word)).wrapping_shl(shift);
    let destination = rd(word);
    match OPC.get(word) {
        OPC_MOVN => cx.regs.set_r(wide, destination, !imm),
        OPC_MOVZ => cx.regs.set_r(wide, destination, imm),
        OPC_MOVK => {
            let kept = cx.regs.xr(destination) & !HALF_MASK.wrapping_shl(shift);
            cx.regs.set_r(wide, destination, kept | imm);
        }
        _ => return cx.illegal(word),
    }
    Exit::Next
}
