use kwemu_state::Vector;
use kwemu_state::field::{BYTE_BITS, DOUBLE_WORD_BITS, WORD_BITS, ones};

use crate::context::Context;
use crate::memory::Memory;
use crate::shared::quad_lanes::HALF_COUNT;

pub type Quad = [u64; HALF_COUNT];

pub const QUAD_BITS: u32 = 128;
pub const BITS_BYTE: u32 = BYTE_BITS;
pub const BITS_HALF: u32 = 16;
pub const BITS_WORD: u32 = WORD_BITS;
pub const BITS_DOUBLE: u32 = DOUBLE_WORD_BITS;
pub const SIZE_BYTE: u32 = 0;
pub const SIZE_HALF: u32 = 1;
pub const SIZE_WORD: u32 = 2;
pub const SIZE_DOUBLE: u32 = 3;
pub const ZERO: Quad = [0; HALF_COUNT];
const FULL_BYTES: u32 = 16;
const HALF_BYTES: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Narrow {
    Byte,
    Half,
    Word,
}

impl Narrow {
    pub const fn of(size: u32) -> Option<Self> {
        match size {
            SIZE_BYTE => Some(Self::Byte),
            SIZE_HALF => Some(Self::Half),
            SIZE_WORD => Some(Self::Word),
            _ => None,
        }
    }
}

macro_rules! per_size {
    ($size:expr, $function:ident($($argument:expr),*)) => {
        match $size {
            $crate::families::simd::lanes::SIZE_BYTE => {
                $function::<{ $crate::families::simd::lanes::BITS_BYTE }>($($argument),*)
            }
            $crate::families::simd::lanes::SIZE_HALF => {
                $function::<{ $crate::families::simd::lanes::BITS_HALF }>($($argument),*)
            }
            $crate::families::simd::lanes::SIZE_WORD => {
                $function::<{ $crate::families::simd::lanes::BITS_WORD }>($($argument),*)
            }
            _ => $function::<{ $crate::families::simd::lanes::BITS_DOUBLE }>($($argument),*),
        }
    };
}

macro_rules! per_narrow {
    ($width:expr, $function:ident($($argument:expr),*)) => {
        match $width {
            $crate::families::simd::lanes::Narrow::Byte => {
                $function::<{ $crate::families::simd::lanes::BITS_BYTE }, { $crate::families::simd::lanes::BITS_HALF }>(
                    $($argument),*
                )
            }
            $crate::families::simd::lanes::Narrow::Half => {
                $function::<{ $crate::families::simd::lanes::BITS_HALF }, { $crate::families::simd::lanes::BITS_WORD }>(
                    $($argument),*
                )
            }
            $crate::families::simd::lanes::Narrow::Word => {
                $function::<{ $crate::families::simd::lanes::BITS_WORD }, { $crate::families::simd::lanes::BITS_DOUBLE }>(
                    $($argument),*
                )
            }
        }
    };
}

pub(super) use per_narrow;
pub(super) use per_size;

#[must_use]
pub const fn element_bits(size: u32) -> u32 {
    BYTE_BITS.wrapping_shl(size)
}

#[must_use]
pub const fn lane_count(q: bool, size: u32) -> u32 {
    let bytes = if q { FULL_BYTES } else { HALF_BYTES };
    bytes.wrapping_shr(size)
}

#[must_use]
pub const fn lane_total<const BITS: u32>() -> u32 {
    QUAD_BITS / BITS
}

#[must_use]
pub fn get<const BITS: u32>(words: &[u64], index: u32) -> u64 {
    let position = index.wrapping_mul(BITS);
    let slot = position / DOUBLE_WORD_BITS;
    match words.get(slot as usize) {
        Some(word) => word.wrapping_shr(position % DOUBLE_WORD_BITS) & ones(BITS),
        None => 0,
    }
}

pub fn put<const BITS: u32>(words: &mut [u64], index: u32, value: u64) {
    let position = index.wrapping_mul(BITS);
    let slot = position / DOUBLE_WORD_BITS;
    let place = position % DOUBLE_WORD_BITS;
    if let Some(word) = words.get_mut(slot as usize) {
        *word = (*word & !ones(BITS).wrapping_shl(place)) | ((value & ones(BITS)).wrapping_shl(place));
    }
}

#[must_use]
pub fn element(quad: &Quad, size: u32, index: u32) -> u64 {
    per_size!(size, get(quad, index))
}

#[must_use]
pub fn with_element(mut quad: Quad, size: u32, index: u32, value: u64) -> Quad {
    per_size!(size, put(&mut quad, index, value));
    quad
}

#[must_use]
pub fn replicate(value: u64, bits: u32) -> u64 {
    if bits >= DOUBLE_WORD_BITS {
        return value;
    }
    let mut result = value & ones(bits);
    let mut width = bits;
    while width < DOUBLE_WORD_BITS {
        result |= result.wrapping_shl(width);
        width = width.wrapping_add(width);
    }
    result
}

#[must_use]
pub fn duplicate(size: u32, value: u64) -> Quad {
    let half = replicate(value, element_bits(size));
    [half, half]
}

#[must_use]
pub fn half_of(quad: &Quad, upper: bool) -> u64 {
    if upper { quad[1] } else { quad[0] }
}

#[must_use]
pub fn read<M: Memory>(cx: &Context<'_, M>, register: u32) -> Quad {
    let vector = cx.regs.v[register as usize];
    [vector.low, vector.high]
}

pub fn write<M: Memory>(cx: &mut Context<'_, M>, register: u32, quad: Quad) {
    cx.regs.v[register as usize] = Vector::new(quad[0], quad[1]);
}

pub fn write_vector<M: Memory>(cx: &mut Context<'_, M>, register: u32, wide: bool, quad: Quad) {
    write(cx, register, if wide { quad } else { [quad[0], 0] });
}

pub fn write_scalar<M: Memory>(cx: &mut Context<'_, M>, register: u32, value: u64) {
    write(cx, register, [value, 0]);
}

pub fn write_narrowed<M: Memory>(cx: &mut Context<'_, M>, register: u32, upper: bool, packed: u64) {
    let low = if upper { read(cx, register)[0] } else { packed };
    let high = if upper { packed } else { 0 };
    write(cx, register, [low, high]);
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATTERN: Quad = [0x0706_0504_0302_0100, 0x0f0e_0d0c_0b0a_0908];

    #[test]
    fn lanes_of_every_width_follow_little_endian_order() {
        assert_eq!(get::<BITS_BYTE>(&PATTERN, 0), 0x00);
        assert_eq!(get::<BITS_BYTE>(&PATTERN, 9), 0x09);
        assert_eq!(get::<BITS_HALF>(&PATTERN, 3), 0x0706);
        assert_eq!(get::<BITS_HALF>(&PATTERN, 4), 0x0908);
        assert_eq!(get::<BITS_WORD>(&PATTERN, 2), 0x0b0a_0908);
        assert_eq!(get::<BITS_DOUBLE>(&PATTERN, 1), 0x0f0e_0d0c_0b0a_0908);
    }

    #[test]
    fn put_replaces_exactly_one_lane() {
        let mut quad = PATTERN;
        put::<BITS_HALF>(&mut quad, 4, 0xffff);
        assert_eq!(quad, [PATTERN[0], 0x0f0e_0d0c_0b0a_ffff]);
        put::<BITS_DOUBLE>(&mut quad, 0, 0);
        assert_eq!(quad, [0, 0x0f0e_0d0c_0b0a_ffff]);
        put::<BITS_BYTE>(&mut quad, 15, 0x1ff);
        assert_eq!(quad[1] >> 56, 0xff);
    }

    #[test]
    fn replicate_fills_sixty_four_bits() {
        assert_eq!(replicate(0x1ab, BITS_BYTE), 0xabab_abab_abab_abab);
        assert_eq!(replicate(0x1_2345, BITS_HALF), 0x2345_2345_2345_2345);
        assert_eq!(replicate(0x1_2345_6789, BITS_WORD), 0x2345_6789_2345_6789);
        assert_eq!(replicate(u64::MAX, BITS_DOUBLE), u64::MAX);
    }
}
