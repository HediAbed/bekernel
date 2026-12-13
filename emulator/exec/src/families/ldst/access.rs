use kwemu_state::field::low_double;
use kwemu_state::{Registers, Vector};

use crate::context::Context;
use crate::error::MemoryFault;
use crate::memory::{Memory, Size};

pub const SCALE_BYTE: u32 = 0;
pub const SCALE_HALF: u32 = 1;
pub const SCALE_WORD: u32 = 2;
pub const SCALE_DOUBLE: u32 = 3;
pub const SCALE_QUAD: u32 = 4;
const HIGH_HALF_SHIFT: u32 = u64::BITS;

#[must_use]
pub const fn size_of_scale(scale: u32) -> Size {
    match scale {
        SCALE_BYTE => Size::Byte,
        SCALE_HALF => Size::Half,
        SCALE_WORD => Size::Word,
        SCALE_DOUBLE => Size::Double,
        _ => Size::Quad,
    }
}

#[must_use]
pub const fn scale_bytes(scale: u32) -> u32 {
    1_u32.wrapping_shl(scale)
}

#[must_use]
pub fn is_aligned(address: u64, bytes: u32) -> bool {
    address & u64::from(bytes.wrapping_sub(1)) == 0
}

#[must_use]
pub fn join_halves(low: u64, high: u64) -> u128 {
    u128::from(low) | u128::from(high).wrapping_shl(HIGH_HALF_SHIFT)
}

pub fn load_scaled<M: Memory>(
    cx: &mut Context<'_, M>,
    scale: u32,
    address: u64,
) -> Result<u128, MemoryFault> {
    cx.load(address, size_of_scale(scale))
}

pub fn load_integer<M: Memory>(
    cx: &mut Context<'_, M>,
    scale: u32,
    address: u64,
) -> Result<u64, MemoryFault> {
    Ok(low_double(load_scaled(cx, scale, address)?))
}

pub fn store_scaled<M: Memory>(
    cx: &mut Context<'_, M>,
    scale: u32,
    address: u64,
    value: u128,
) -> Result<(), MemoryFault> {
    cx.store(address, size_of_scale(scale), value)
}

pub fn store_integer<M: Memory>(
    cx: &mut Context<'_, M>,
    scale: u32,
    address: u64,
    value: u64,
) -> Result<(), MemoryFault> {
    store_scaled(cx, scale, address, u128::from(value))
}

pub fn aligned_base<M: Memory>(cx: &mut Context<'_, M>, base_register: u32, bytes: u32) -> Option<u64> {
    let address = cx.regs.xsp(base_register);
    if is_aligned(address, bytes) {
        return Some(address);
    }
    cx.misaligned(address);
    None
}

#[must_use]
pub fn vector(regs: &Registers, number: u32) -> u128 {
    u128::from(regs.v[number as usize])
}

pub fn set_vector(regs: &mut Registers, number: u32, value: u128) {
    regs.v[number as usize] = Vector::from(value);
}
