use kwemu_state::Exit;
use kwemu_state::field::{Field, VECTOR, rd, sign_extend};

use super::access::{
    SCALE_DOUBLE, SCALE_WORD, load_integer, load_scaled, set_vector,
};
use crate::context::Context;
use crate::error::MemoryFault;
use crate::memory::Memory;

const OPC: Field = Field::new(31, 30);
const IMMEDIATE: Field = Field::new(23, 5);
const OPC_WORD: u32 = 0;
const OPC_DOUBLE: u32 = 1;
const OPC_SIGNED_WORD: u32 = 2;
const OPC_PREFETCH: u32 = 3;
const IMMEDIATE_SHIFT: u32 = 2;
const IMMEDIATE_BITS: u32 = 21;
const SIGNED_WORD_BITS: u32 = 32;
const VECTOR_SCALE_BASE: u32 = 2;

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Result<Exit, MemoryFault> {
    let displacement = sign_extend(u64::from(IMMEDIATE.get(word)).wrapping_shl(IMMEDIATE_SHIFT), IMMEDIATE_BITS);
    let address = cx.regs.pc.wrapping_add(displacement);
    let target = rd(word);
    let opc = OPC.get(word);
    if VECTOR.is_set(word) {
        return vector(cx, word, opc, address);
    }
    match opc {
        OPC_WORD => {
            let value = load_integer(cx, SCALE_WORD, address)?;
            cx.regs.set_x(target, value);
        }
        OPC_DOUBLE => {
            let value = load_integer(cx, SCALE_DOUBLE, address)?;
            cx.regs.set_x(target, value);
        }
        OPC_SIGNED_WORD => {
            let value = load_integer(cx, SCALE_WORD, address)?;
            cx.regs.set_x(target, sign_extend(value, SIGNED_WORD_BITS));
        }
        _ => {}
    }
    Ok(Exit::Next)
}

fn vector<M: Memory>(cx: &mut Context<'_, M>, word: u32, opc: u32, address: u64) -> Result<Exit, MemoryFault> {
    if opc == OPC_PREFETCH {
        return Ok(cx.illegal(word));
    }
    let value = load_scaled(cx, opc.wrapping_add(VECTOR_SCALE_BASE), address)?;
    set_vector(cx.regs, rd(word), value);
    Ok(Exit::Next)
}
