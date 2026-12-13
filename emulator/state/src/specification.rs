use crate::arith::{EXTEND_SXTB, EXTEND_SXTH, EXTEND_SXTW, EXTEND_UXTB, EXTEND_UXTH, EXTEND_UXTW};
use crate::arith::{Flagged, SHIFT_ASR, SHIFT_LSL, SHIFT_LSR, SHIFT_ROR};
use crate::field::{DOUBLE_WORD_BITS, LOW_WORD_MASK, WORD_BITS, low_double, low_word, ones, sign_extend};
use crate::flags::{C, N, V, Z};
use crate::operand::{BitMasks, HALF_MASK, decode_bit_masks};

const FLAG_COUNT: usize = 4;
const SIGN_BIT_32: u32 = 31;
const SIGN_BIT_64: u32 = 63;
const BYTE_BITS: u32 = 8;
const HALF_BITS: u32 = 16;
const BYTE_MASK: u64 = 0xff;
const HALF_BYTES_MASK: u64 = 0x00ff_00ff_00ff_00ff;
const OPC_SBFM: u32 = 0;
const OPC_BFM: u32 = 1;

#[must_use]
pub const fn add_with_carry(wide: bool, a: u64, b: u64, carry: bool) -> Flagged {
    if wide { add_with_carry_64(a, b, carry) } else { add_with_carry_32(low_word(a), low_word(b), carry) }
}

#[must_use]
pub const fn add_sub(wide: bool, a: u64, b: u64, subtract: bool) -> Flagged {
    if subtract { add_with_carry(wide, a, !b, true) } else { add_with_carry(wide, a, b, false) }
}

const fn flag_bit(set: bool, bit: u32) -> u32 {
    if set { bit } else { 0 }
}

const fn flag_bits(flags: [bool; FLAG_COUNT]) -> u32 {
    let [negative, zero, carry, overflow] = flags;
    flag_bit(negative, N) | flag_bit(zero, Z) | flag_bit(carry, C) | flag_bit(overflow, V)
}

const fn add_with_carry_64(a: u64, b: u64, carry: bool) -> Flagged {
    let (first, first_carry) = a.overflowing_add(b);
    let (result, second_carry) = first.overflowing_add(carry as u64);
    let overflow = ((a ^ result) & (b ^ result)).wrapping_shr(SIGN_BIT_64) != 0;
    Flagged {
        result,
        nzcv: flag_bits([
            result.wrapping_shr(SIGN_BIT_64) != 0,
            result == 0,
            first_carry | second_carry,
            overflow,
        ]),
    }
}

const fn add_with_carry_32(a: u32, b: u32, carry: bool) -> Flagged {
    let (first, first_carry) = a.overflowing_add(b);
    let (result, second_carry) = first.overflowing_add(carry as u32);
    let overflow = ((a ^ result) & (b ^ result)).wrapping_shr(SIGN_BIT_32) != 0;
    Flagged {
        result: result as u64,
        nzcv: flag_bits([
            result.wrapping_shr(SIGN_BIT_32) != 0,
            result == 0,
            first_carry | second_carry,
            overflow,
        ]),
    }
}

#[must_use]
pub const fn nz_logic(wide: bool, result: u64) -> u32 {
    let value = if wide { result } else { result & LOW_WORD_MASK };
    let sign = if wide { SIGN_BIT_64 } else { SIGN_BIT_32 };
    flag_bits([value.wrapping_shr(sign) & 1 != 0, value == 0, false, false])
}

#[must_use]
pub const fn shift_reg(wide: bool, value: u64, kind: u32, amount: u32) -> u64 {
    if wide { shift_64(value, kind, amount) } else { shift_32(low_word(value), kind, amount) as u64 }
}

const fn shift_64(value: u64, kind: u32, amount: u32) -> u64 {
    match kind {
        SHIFT_LSL => value.wrapping_shl(amount),
        SHIFT_LSR => value.wrapping_shr(amount),
        SHIFT_ASR => value.cast_signed().wrapping_shr(amount).cast_unsigned(),
        _ => value.rotate_right(amount),
    }
}

const fn shift_32(value: u32, kind: u32, amount: u32) -> u32 {
    match kind {
        SHIFT_LSL => value.wrapping_shl(amount),
        SHIFT_LSR => value.wrapping_shr(amount),
        SHIFT_ASR => value.cast_signed().wrapping_shr(amount).cast_unsigned(),
        _ => value.rotate_right(amount),
    }
}

#[must_use]
pub const fn extend_reg(value: u64, option: u32, shift: u32) -> u64 {
    let extended = match option {
        EXTEND_UXTB => value & BYTE_MASK,
        EXTEND_UXTH => value & HALF_MASK,
        EXTEND_UXTW => value & crate::field::LOW_WORD_MASK,
        EXTEND_SXTB => sign_extend(value, BYTE_BITS),
        EXTEND_SXTH => sign_extend(value, HALF_BITS),
        EXTEND_SXTW => sign_extend(value, WORD_BITS),
        _ => value,
    };
    extended.wrapping_shl(shift)
}

#[must_use]
pub fn bitfield(
    wide: bool,
    opc: u32,
    (old, source): (u64, u64),
    (rotation, stop): (u32, u32),
) -> Option<u64> {
    let datasize = if wide { DOUBLE_WORD_BITS } else { WORD_BITS };
    let masks = decode_bit_masks(u32::from(wide), stop, rotation, false, datasize)?;
    Some(bitfield_op(wide, opc, (old, source), (rotation, stop), masks))
}

fn bitfield_op(
    wide: bool,
    opc: u32,
    (old, source): (u64, u64),
    (rotation, stop): (u32, u32),
    masks: BitMasks,
) -> u64 {
    let base = if opc == OPC_BFM { old } else { 0 };
    let bottom = (base & !masks.wmask) | (shift_reg(wide, source, SHIFT_ROR, rotation) & masks.wmask);
    let top = if opc == OPC_SBFM { 0_u64.wrapping_sub(source.wrapping_shr(stop) & 1) } else { base };
    (top & !masks.tmask) | (bottom & masks.tmask)
}

#[must_use]
pub const fn extr(wide: bool, (high, low): (u64, u64), lsb: u32) -> u64 {
    if lsb == 0 {
        return low;
    }
    let width = if wide { DOUBLE_WORD_BITS } else { WORD_BITS };
    low.wrapping_shr(lsb) | high.wrapping_shl(width.wrapping_sub(lsb))
}

#[must_use]
pub const fn udiv(wide: bool, a: u64, b: u64) -> u64 {
    if b == 0 {
        return 0;
    }
    if wide {
        return a.wrapping_div(b);
    }
    low_word(a).wrapping_div(low_word(b)) as u64
}

#[must_use]
pub const fn sdiv(wide: bool, a: u64, b: u64) -> u64 {
    if b == 0 {
        return 0;
    }
    if wide {
        let (x, y) = (a.cast_signed(), b.cast_signed());
        return if y == -1 { 0_u64.wrapping_sub(a) } else { x.wrapping_div(y).cast_unsigned() };
    }
    let (x, y) = (low_word(a).cast_signed(), low_word(b).cast_signed());
    (if y == -1 { 0_u32.wrapping_sub(low_word(a)) } else { x.wrapping_div(y).cast_unsigned() }) as u64
}

#[must_use]
pub const fn rev16(a: u64) -> u64 {
    (a.wrapping_shr(BYTE_BITS) & HALF_BYTES_MASK) | (a & HALF_BYTES_MASK).wrapping_shl(BYTE_BITS)
}

#[must_use]
pub const fn rev32(a: u64) -> u64 {
    a.swap_bytes().rotate_right(WORD_BITS)
}

#[must_use]
pub const fn cls(wide: bool, a: u64) -> u64 {
    if wide {
        return (a ^ a.wrapping_shl(1) | 1).leading_zeros() as u64;
    }
    let narrow = low_word(a);
    (narrow ^ narrow.wrapping_shl(1) | 1).leading_zeros() as u64
}

#[must_use]
pub const fn accumulate(accumulator: u64, product: u64, subtract: bool) -> u64 {
    if subtract { accumulator.wrapping_sub(product) } else { accumulator.wrapping_add(product) }
}

#[must_use]
pub const fn long_product(n: u64, m: u64, signed: bool) -> u64 {
    if signed {
        sign_extend(n, WORD_BITS).wrapping_mul(sign_extend(m, WORD_BITS))
    } else {
        (n & LOW_WORD_MASK).wrapping_mul(m & LOW_WORD_MASK)
    }
}

#[must_use]
pub fn umulh(a: u64, b: u64) -> u64 {
    low_double((u128::from(a) * u128::from(b)) >> DOUBLE_WORD_BITS)
}

#[must_use]
pub fn smulh(a: u64, b: u64) -> u64 {
    low_double(
        ((i128::from(a.cast_signed()) * i128::from(b.cast_signed())) >> DOUBLE_WORD_BITS).cast_unsigned(),
    )
}

#[must_use]
pub const fn ones_of(bits: u32) -> u64 {
    ones(bits)
}
