use kwemu_state::Exit;
use kwemu_state::field::{BYTE_BITS, Bit, Field, LOW_WORD_MASK, RM, RN, RT, RT2, ones};
use kwemu_state::hart::SHARED_MEMORY;
use kwemu_state::registers::ZERO_OR_STACK;

use super::access::{
    SCALE_DOUBLE, aligned_base, join_halves, scale_bytes, size_of_scale,
};
use super::{atomic, monitor};
use crate::context::Context;
use crate::error::MemoryFault;
use crate::memory::{Memory, Size};

const SIZE: Field = Field::new(31, 30);
const ORDERED: Bit = Bit::new(23);
const LOAD: Bit = Bit::new(22);
const PAIR_FORM: Bit = Bit::new(21);
const RELEASE_ACQUIRE: Bit = Bit::new(15);
const FIRST_PAIR_SIZE: u32 = 2;
const WORD_SHIFT: u32 = 32;
const PAIR_WORD_BYTES: u32 = 8;
const PAIR_DOUBLE_BYTES: u32 = 16;
const HIGH_HALF_OFFSET: u64 = 8;

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Result<Exit, MemoryFault> {
    let size = SIZE.get(word);
    if ORDERED.is_set(word) {
        return ordered(cx, word, size);
    }
    if PAIR_FORM.is_set(word) {
        return pair_form(cx, word, size);
    }
    let status = RM.get(word);
    let load = LOAD.is_set(word);
    if RT2.get(word) != ZERO_OR_STACK || (load && status != ZERO_OR_STACK) {
        return Ok(cx.illegal(word));
    }
    if load {
        load_exclusive(cx, size, RN.get(word), RT.get(word))
    } else {
        store_exclusive(cx, size, status, RN.get(word), RT.get(word))
    }
}

fn ordered<M: Memory>(cx: &mut Context<'_, M>, word: u32, size: u32) -> Result<Exit, MemoryFault> {
    if PAIR_FORM.is_set(word) {
        return atomic::compare_swap(cx, word);
    }
    if !RELEASE_ACQUIRE.is_set(word) || RM.get(word) != ZERO_OR_STACK || RT2.get(word) != ZERO_OR_STACK {
        return Ok(cx.illegal(word));
    }
    if LOAD.is_set(word) {
        load_acquire(cx, size, RN.get(word), RT.get(word))
    } else {
        store_release(cx, size, RN.get(word), RT.get(word))
    }
}

fn pair_form<M: Memory>(cx: &mut Context<'_, M>, word: u32, size: u32) -> Result<Exit, MemoryFault> {
    if size < FIRST_PAIR_SIZE {
        return atomic::compare_swap(cx, word);
    }
    let wide = size == SCALE_DOUBLE;
    let status = RM.get(word);
    if !LOAD.is_set(word) {
        return store_exclusive_pair(cx, wide, status, (RN.get(word), RT.get(word), RT2.get(word)));
    }
    if status != ZERO_OR_STACK {
        return Ok(cx.illegal(word));
    }
    load_exclusive_pair(cx, wide, (RN.get(word), RT.get(word), RT2.get(word)))
}

fn load_atomic<M: Memory>(cx: &mut Context<'_, M>, scale: u32, address: u64) -> Result<u64, MemoryFault> {
    cx.memory.load_atomic(address, size_of_scale(scale))
}

fn store_conditional<M: Memory>(
    cx: &mut Context<'_, M>,
    scale: u32,
    address: u64,
    expected: u64,
    new: u64,
) -> Result<bool, MemoryFault> {
    let size = size_of_scale(scale);
    if !SHARED_MEMORY {
        cx.memory.store_atomic(address, size, new)?;
        return Ok(true);
    }
    let mask = ones(BYTE_BITS.wrapping_shl(scale));
    let old = cx.memory.compare_exchange(address, size, expected, new)?;
    Ok(old == expected & mask)
}

fn store_pair_128<M: Memory>(
    cx: &mut Context<'_, M>,
    address: u64,
    expected: (u64, u64),
    new: (u64, u64),
) -> Result<bool, MemoryFault> {
    if !SHARED_MEMORY {
        cx.memory.store(address, Size::Quad, join_halves(new.0, new.1))?;
        return Ok(true);
    }
    Ok(cx.memory.compare_exchange_pair(address, expected, new)? == expected)
}

pub fn load_exclusive<M: Memory>(
    cx: &mut Context<'_, M>,
    scale: u32,
    base: u32,
    target: u32,
) -> Result<Exit, MemoryFault> {
    let bytes = scale_bytes(scale);
    let Some(address) = aligned_base(cx, base, bytes) else {
        return Ok(Exit::Trap);
    };
    let value = load_atomic(cx, scale, address)?;
    monitor::open(cx, address, bytes, value, 0);
    cx.regs.set_x(target, value);
    Ok(Exit::Next)
}

pub fn store_exclusive<M: Memory>(
    cx: &mut Context<'_, M>,
    scale: u32,
    status: u32,
    base: u32,
    source: u32,
) -> Result<Exit, MemoryFault> {
    let bytes = scale_bytes(scale);
    let Some(address) = aligned_base(cx, base, bytes) else {
        return Ok(Exit::Trap);
    };
    let value = cx.regs.xr(source);
    let mut stored = false;
    if monitor::holds(cx, address, bytes) {
        stored = store_conditional(cx, scale, address, cx.hart.reservation_value, value)?;
    }
    monitor::close(cx);
    cx.regs.set_x(status, u64::from(!stored));
    Ok(Exit::Next)
}

fn load_pair_halves<M: Memory>(
    cx: &mut Context<'_, M>,
    wide: bool,
    address: u64,
) -> Result<(u64, u64), MemoryFault> {
    if wide {
        let first = load_atomic(cx, SCALE_DOUBLE, address)?;
        let second = load_atomic(cx, SCALE_DOUBLE, address.wrapping_add(HIGH_HALF_OFFSET))?;
        monitor::open(cx, address, PAIR_DOUBLE_BYTES, first, second);
        return Ok((first, second));
    }
    let both = load_atomic(cx, SCALE_DOUBLE, address)?;
    let second = both.wrapping_shr(WORD_SHIFT);
    monitor::open(cx, address, PAIR_WORD_BYTES, both, second);
    Ok((both & LOW_WORD_MASK, second))
}

pub fn load_exclusive_pair<M: Memory>(
    cx: &mut Context<'_, M>,
    wide: bool,
    (base, first, second): (u32, u32, u32),
) -> Result<Exit, MemoryFault> {
    let bytes = if wide { PAIR_DOUBLE_BYTES } else { PAIR_WORD_BYTES };
    let Some(address) = aligned_base(cx, base, bytes) else {
        return Ok(Exit::Trap);
    };
    let (low, high) = load_pair_halves(cx, wide, address)?;
    cx.regs.set_x(first, low);
    cx.regs.set_x(second, high);
    Ok(Exit::Next)
}

fn store_pair_values<M: Memory>(
    cx: &mut Context<'_, M>,
    wide: bool,
    address: u64,
    values: (u64, u64),
) -> Result<bool, MemoryFault> {
    let first_value = cx.hart.reservation_value;
    if wide {
        let expected = (first_value, cx.private.exclusive_second);
        return store_pair_128(cx, address, expected, values);
    }
    let packed = (values.0 & LOW_WORD_MASK) | values.1.wrapping_shl(WORD_SHIFT);
    store_conditional(cx, SCALE_DOUBLE, address, first_value, packed)
}

pub fn store_exclusive_pair<M: Memory>(
    cx: &mut Context<'_, M>,
    wide: bool,
    status: u32,
    (base, first, second): (u32, u32, u32),
) -> Result<Exit, MemoryFault> {
    let bytes = if wide { PAIR_DOUBLE_BYTES } else { PAIR_WORD_BYTES };
    let Some(address) = aligned_base(cx, base, bytes) else {
        return Ok(Exit::Trap);
    };
    let values = (cx.regs.xr(first), cx.regs.xr(second));
    let mut stored = false;
    if monitor::holds(cx, address, bytes) {
        stored = store_pair_values(cx, wide, address, values)?;
    }
    monitor::close(cx);
    cx.regs.set_x(status, u64::from(!stored));
    Ok(Exit::Next)
}

pub fn load_acquire<M: Memory>(
    cx: &mut Context<'_, M>,
    scale: u32,
    base: u32,
    target: u32,
) -> Result<Exit, MemoryFault> {
    let Some(address) = aligned_base(cx, base, scale_bytes(scale)) else {
        return Ok(Exit::Trap);
    };
    let value = load_atomic(cx, scale, address)?;
    cx.regs.set_x(target, value);
    Ok(Exit::Next)
}

pub fn store_release<M: Memory>(
    cx: &mut Context<'_, M>,
    scale: u32,
    base: u32,
    source: u32,
) -> Result<Exit, MemoryFault> {
    let Some(address) = aligned_base(cx, base, scale_bytes(scale)) else {
        return Ok(Exit::Trap);
    };
    let value = cx.regs.xr(source);
    cx.memory.store_atomic(address, size_of_scale(scale), value)?;
    Ok(Exit::Next)
}
