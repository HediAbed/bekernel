use kwemu_state::Exit;
use kwemu_state::field::{Bit, Field, RN, RT, RT2, VECTOR, sign_extend};

use super::access::{
    SCALE_DOUBLE, SCALE_WORD, load_integer, load_scaled, scale_bytes, set_vector, store_integer, store_scaled,
    vector,
};
use crate::context::Context;
use crate::error::MemoryFault;
use crate::memory::Memory;

const INDEX: Field = Field::new(25, 23);
const OPC: Field = Field::new(31, 30);
const OFFSET: Field = Field::new(21, 15);
const LOAD: Bit = Bit::new(22);
const INDEX_NO_ALLOCATE: u32 = 0;
const INDEX_POST: u32 = 1;
const INDEX_PRE: u32 = 3;
const OPC_SIGNED_WORD: u32 = 1;
const OPC_DOUBLE: u32 = 2;
const OPC_RESERVED: u32 = 3;
const VECTOR_SCALE_BASE: u32 = 2;
const OFFSET_BITS: u32 = 7;
const SIGNED_WORD_BITS: u32 = 32;

#[derive(Clone, Copy)]
struct Pair {
    index: u32,
    vector: bool,
    load: bool,
    signed: bool,
    scale: u32,
}

#[derive(Clone, Copy)]
struct Target {
    address: u64,
    writeback: Option<u64>,
    base_register: u32,
    first: u32,
    second: u32,
}

fn decode(word: u32) -> Option<Pair> {
    let index = INDEX.get(word);
    let opc = OPC.get(word);
    if index > INDEX_PRE || opc == OPC_RESERVED {
        return None;
    }
    let vector = VECTOR.is_set(word);
    let load = LOAD.is_set(word);
    let scale = if vector {
        opc.wrapping_add(VECTOR_SCALE_BASE)
    } else if opc == OPC_DOUBLE {
        SCALE_DOUBLE
    } else {
        SCALE_WORD
    };
    let signed = !vector && opc == OPC_SIGNED_WORD;
    if signed && (!load || index == INDEX_NO_ALLOCATE) {
        return None;
    }
    Some(Pair { index, vector, load, signed, scale })
}

fn target<M: Memory>(cx: &Context<'_, M>, word: u32, pair: Pair) -> Target {
    let base_register = RN.get(word);
    let base = cx.regs.xsp(base_register);
    let offset = sign_extend(u64::from(OFFSET.get(word)), OFFSET_BITS).wrapping_shl(pair.scale);
    let moved = base.wrapping_add(offset);
    let address = if pair.index == INDEX_POST { base } else { moved };
    let updates = pair.index == INDEX_POST || pair.index == INDEX_PRE;
    Target {
        address,
        writeback: if updates { Some(moved) } else { None },
        base_register,
        first: RT.get(word),
        second: RT2.get(word),
    }
}

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Result<Exit, MemoryFault> {
    let Some(pair) = decode(word) else {
        return Ok(cx.illegal(word));
    };
    let target = target(cx, word, pair);
    if pair.load {
        load(cx, pair, target)?;
    } else {
        store(cx, pair, target)?;
    }
    Ok(Exit::Next)
}

fn write_back<M: Memory>(cx: &mut Context<'_, M>, target: Target) {
    if let Some(value) = target.writeback {
        cx.regs.set_xsp(target.base_register, value);
    }
}

fn load<M: Memory>(cx: &mut Context<'_, M>, pair: Pair, target: Target) -> Result<(), MemoryFault> {
    let second_address = target.address.wrapping_add(u64::from(scale_bytes(pair.scale)));
    if pair.vector {
        let first = load_scaled(cx, pair.scale, target.address)?;
        let second = load_scaled(cx, pair.scale, second_address)?;
        write_back(cx, target);
        set_vector(cx.regs, target.first, first);
        set_vector(cx.regs, target.second, second);
        return Ok(());
    }
    let mut first = load_integer(cx, pair.scale, target.address)?;
    let mut second = load_integer(cx, pair.scale, second_address)?;
    if pair.signed {
        first = sign_extend(first, SIGNED_WORD_BITS);
        second = sign_extend(second, SIGNED_WORD_BITS);
    }
    write_back(cx, target);
    cx.regs.set_x(target.first, first);
    cx.regs.set_x(target.second, second);
    Ok(())
}

fn store<M: Memory>(cx: &mut Context<'_, M>, pair: Pair, target: Target) -> Result<(), MemoryFault> {
    let element = u64::from(scale_bytes(pair.scale));
    let second_address = target.address.wrapping_add(element);
    cx.probe_write(target.address, element.wrapping_add(element))?;
    if pair.vector {
        let first = vector(cx.regs, target.first);
        let second = vector(cx.regs, target.second);
        store_scaled(cx, pair.scale, target.address, first)?;
        store_scaled(cx, pair.scale, second_address, second)?;
    } else {
        let first = cx.regs.xr(target.first);
        let second = cx.regs.xr(target.second);
        store_integer(cx, pair.scale, target.address, first)?;
        store_integer(cx, pair.scale, second_address, second)?;
    }
    write_back(cx, target);
    Ok(())
}
