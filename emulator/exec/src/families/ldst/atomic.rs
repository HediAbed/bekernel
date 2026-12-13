use kwemu_state::field::{Bit, Field, LOW_WORD_MASK, RM, RN, RT, RT2, VECTOR};
use kwemu_state::registers::ZERO_OR_STACK;
use kwemu_state::{Exit, Feature};

use super::access::{SCALE_DOUBLE, SCALE_HALF, aligned_base, scale_bytes, size_of_scale};
use crate::context::Context;
use crate::error::MemoryFault;
use crate::memory::{AtomicOperation, Memory};

const SIZE: Field = Field::new(31, 30);
const OPCODE: Field = Field::new(14, 12);
const SWAP_FORM: Bit = Bit::new(15);
const SIMD_RESERVED: Bit = Bit::new(25);
const ORDERED: Bit = Bit::new(23);
const OPCODE_ADD: u32 = 0;
const OPCODE_CLEAR: u32 = 1;
const OPCODE_XOR: u32 = 2;
const OPCODE_SET: u32 = 3;
const OPCODE_SIGNED_MAX: u32 = 4;
const OPCODE_SIGNED_MIN: u32 = 5;
const OPCODE_UNSIGNED_MAX: u32 = 6;
const OPCODE_SWAP: u32 = 0;
const WORD_SHIFT: u32 = 32;
const PAIR_WORD_BYTES: u32 = 8;
const PAIR_DOUBLE_BYTES: u32 = 16;
const PAIR_PARITY_MASK: u32 = 1;

fn operation_of(word: u32) -> Option<AtomicOperation> {
    let opcode = OPCODE.get(word);
    if SWAP_FORM.is_set(word) {
        return if opcode == OPCODE_SWAP { Some(AtomicOperation::Swap) } else { None };
    }
    Some(match opcode {
        OPCODE_ADD => AtomicOperation::Add,
        OPCODE_CLEAR => AtomicOperation::Clear,
        OPCODE_XOR => AtomicOperation::Xor,
        OPCODE_SET => AtomicOperation::Set,
        OPCODE_SIGNED_MAX => AtomicOperation::SignedMax,
        OPCODE_SIGNED_MIN => AtomicOperation::SignedMin,
        OPCODE_UNSIGNED_MAX => AtomicOperation::UnsignedMax,
        _ => AtomicOperation::UnsignedMin,
    })
}

pub fn memory_operation<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Result<Exit, MemoryFault> {
    if !cx.isa().has(Feature::Lse) || VECTOR.is_set(word) || SIMD_RESERVED.is_set(word) {
        return Ok(cx.illegal(word));
    }
    let Some(operation) = operation_of(word) else {
        return Ok(cx.illegal(word));
    };
    load_operation(cx, SIZE.get(word), operation, (RM.get(word), RN.get(word), RT.get(word)))
}

fn load_operation<M: Memory>(
    cx: &mut Context<'_, M>,
    scale: u32,
    operation: AtomicOperation,
    (source, base, target): (u32, u32, u32),
) -> Result<Exit, MemoryFault> {
    let Some(address) = aligned_base(cx, base, scale_bytes(scale)) else {
        return Ok(Exit::Trap);
    };
    let operand = cx.regs.xr(source);
    let old = cx.memory.read_modify_write(address, size_of_scale(scale), operation, operand)?;
    cx.regs.set_x(target, old);
    Ok(Exit::Next)
}

pub fn compare_swap<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Result<Exit, MemoryFault> {
    if !cx.isa().has(Feature::Lse) || RT2.get(word) != ZERO_OR_STACK {
        return Ok(cx.illegal(word));
    }
    let scale = SIZE.get(word);
    let registers = (RM.get(word), RN.get(word), RT.get(word));
    if ORDERED.is_set(word) {
        return compare_and_swap(cx, scale, registers);
    }
    if registers.0 & PAIR_PARITY_MASK != 0 || registers.2 & PAIR_PARITY_MASK != 0 {
        return Ok(cx.illegal(word));
    }
    compare_and_swap_pair(cx, scale == SCALE_HALF, registers)
}

fn compare_and_swap<M: Memory>(
    cx: &mut Context<'_, M>,
    scale: u32,
    (compare, base, new): (u32, u32, u32),
) -> Result<Exit, MemoryFault> {
    let Some(address) = aligned_base(cx, base, scale_bytes(scale)) else {
        return Ok(Exit::Trap);
    };
    let expected = cx.regs.xr(compare);
    let replacement = cx.regs.xr(new);
    let old = cx.memory.compare_exchange(address, size_of_scale(scale), expected, replacement)?;
    cx.regs.set_x(compare, old);
    Ok(Exit::Next)
}

fn pack(first: u64, second: u64) -> u64 {
    (first & LOW_WORD_MASK) | second.wrapping_shl(WORD_SHIFT)
}

fn compare_and_swap_pair<M: Memory>(
    cx: &mut Context<'_, M>,
    wide: bool,
    (compare, base, new): (u32, u32, u32),
) -> Result<Exit, MemoryFault> {
    let bytes = if wide { PAIR_DOUBLE_BYTES } else { PAIR_WORD_BYTES };
    let Some(address) = aligned_base(cx, base, bytes) else {
        return Ok(Exit::Trap);
    };
    let compare_second = compare.wrapping_add(1);
    let new_second = new.wrapping_add(1);
    let expected = (cx.regs.xr(compare), cx.regs.xr(compare_second));
    let replacement = (cx.regs.xr(new), cx.regs.xr(new_second));
    let (first, second) = if wide {
        cx.memory.compare_exchange_pair(address, expected, replacement)?
    } else {
        let old = cx.memory.compare_exchange(
            address,
            size_of_scale(SCALE_DOUBLE),
            pack(expected.0, expected.1),
            pack(replacement.0, replacement.1),
        )?;
        (old & LOW_WORD_MASK, old.wrapping_shr(WORD_SHIFT))
    };
    cx.regs.set_x(compare, first);
    cx.regs.set_x(compare_second, second);
    Ok(Exit::Next)
}
