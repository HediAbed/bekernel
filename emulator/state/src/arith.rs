use crate::field::low_word;

pub const SHIFT_LSL: u32 = 0;
pub const SHIFT_LSR: u32 = 1;
pub const SHIFT_ASR: u32 = 2;
pub const SHIFT_ROR: u32 = 3;
pub const EXTEND_UXTB: u32 = 0;
pub const EXTEND_UXTH: u32 = 1;
pub const EXTEND_UXTW: u32 = 2;
pub const EXTEND_UXTX: u32 = 3;
pub const EXTEND_SXTB: u32 = 4;
pub const EXTEND_SXTH: u32 = 5;
pub const EXTEND_SXTW: u32 = 6;
pub const EXTEND_SXTX: u32 = 7;
pub const NARROW_SHIFT: u32 = 32;
pub const BITFIELD_SBFM: u32 = 0;
pub const BITFIELD_BFM: u32 = 1;
const WIDE_SHIFT: u32 = 0;
pub const REGISTER_BITS: u32 = 64;
const SIGN_BIT: u32 = 63;
const FLAG_N_BIT: u32 = 31;
const FLAG_Z_BIT: u32 = 30;
const FLAG_C_BIT: u32 = 29;
const FLAG_V_BIT: u32 = 28;
const WIDE_AMOUNT_MASK: u32 = 63;
const NARROW_AMOUNT_MASK: u32 = 31;
const EXTEND_WIDTH_MASK: u32 = 3;
const EXTEND_SIGNED: u32 = 4;
const EXTEND_FULL: u32 = 3;
const EXTEND_BASE_WIDTH: u32 = 8;
const HALF_BYTES: u64 = 0x00ff_00ff_00ff_00ff;
const BYTE_BITS: u32 = 8;
const LIMB_BITS: u32 = 16;
const LIMB_MASK: u64 = 0xffff;
const LIMBS: u32 = 4;
const COLUMNS: u32 = 8;
const HIGH_FIRST_COLUMN: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flagged {
    pub result: u64,
    pub nzcv: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transform {
    pub left: u32,
    pub right: u32,
    pub mask: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shifts {
    pub left: u32,
    pub right: u32,
    pub rotate: u32,
    pub field: u64,
}

const fn bit(set: bool) -> u64 {
    if set { 1 } else { 0 }
}

#[must_use]
pub const fn all(value: u64) -> u64 {
    0_u64.wrapping_sub(value)
}

#[must_use]
pub const fn width_shift(wide: bool) -> u32 {
    if wide { WIDE_SHIFT } else { NARROW_SHIFT }
}

#[must_use]
pub const fn width_mask(narrow_shift: u32) -> u64 {
    u64::MAX.wrapping_shr(narrow_shift)
}

#[must_use]
pub const fn add_flags(a: u64, b: u64, carry: u64) -> Flagged {
    let first = a.wrapping_add(b);
    let result = first.wrapping_add(carry);
    let carried = bit(first < a) | bit(result < first);
    let negative = result.wrapping_shr(SIGN_BIT);
    let zero = bit(result == 0);
    let overflow = ((a ^ result) & (b ^ result)).wrapping_shr(SIGN_BIT);
    let flags = negative.wrapping_shl(FLAG_N_BIT)
        | zero.wrapping_shl(FLAG_Z_BIT)
        | carried.wrapping_shl(FLAG_C_BIT)
        | overflow.wrapping_shl(FLAG_V_BIT);
    Flagged { result, nzcv: low_word(flags) }
}

#[must_use]
pub const fn add_with_carry(wide: bool, a: u64, b: u64, carry: bool) -> Flagged {
    let shift = width_shift(wide);
    let sum = add_flags(a.wrapping_shl(shift), b.wrapping_shl(shift), bit(carry).wrapping_shl(shift));
    Flagged { result: sum.result.wrapping_shr(shift), nzcv: sum.nzcv }
}

#[must_use]
pub const fn add_sub(wide: bool, a: u64, b: u64, subtract: bool) -> Flagged {
    add_with_carry(wide, a, b ^ all(bit(subtract)), subtract)
}

#[must_use]
pub const fn logic_flags(shifted_result: u64) -> u32 {
    let negative = shifted_result.wrapping_shr(SIGN_BIT).wrapping_shl(FLAG_N_BIT);
    low_word(negative | bit(shifted_result == 0).wrapping_shl(FLAG_Z_BIT))
}

#[must_use]
pub const fn nz_logic(wide: bool, result: u64) -> u32 {
    logic_flags(result.wrapping_shl(width_shift(wide)))
}

#[must_use]
pub const fn op2(value: u64, left: u32, right: u32, mask: u64) -> u64 {
    value.wrapping_shl(left).cast_signed().wrapping_shr(right).cast_unsigned() & mask
}

#[must_use]
pub const fn shift_reg(wide: bool, value: u64, kind: u32, amount: u32) -> u64 {
    let narrow = width_shift(wide);
    let mask = width_mask(narrow);
    let count = amount & if wide { WIDE_AMOUNT_MASK } else { NARROW_AMOUNT_MASK };
    match kind {
        SHIFT_LSL => value.wrapping_shl(count) & mask,
        SHIFT_LSR => (value & mask).wrapping_shr(count),
        SHIFT_ASR => {
            value.wrapping_shl(narrow).cast_signed().wrapping_shr(count + narrow).cast_unsigned() & mask
        }
        _ => ((value & mask) | (value.wrapping_shl(narrow) & !mask)).rotate_right(count) & mask,
    }
}

#[must_use]
pub const fn extend_transform(option: u32, shift: u32) -> Transform {
    if option & EXTEND_WIDTH_MASK == EXTEND_FULL {
        return Transform { left: shift, right: 0, mask: u64::MAX };
    }
    let width = EXTEND_BASE_WIDTH << (option & EXTEND_WIDTH_MASK);
    let mask =
        if option & EXTEND_SIGNED != 0 { u64::MAX } else { width_mask(REGISTER_BITS - width) << shift };
    Transform { left: REGISTER_BITS - width, right: REGISTER_BITS - width - shift, mask }
}

#[must_use]
pub const fn extend_reg(value: u64, option: u32, shift: u32) -> u64 {
    let transform = extend_transform(option, shift);
    op2(value, transform.left, transform.right, transform.mask)
}

#[must_use]
pub const fn load_extend(value: u64, sign_shift: u32, word_form: bool) -> u64 {
    value.wrapping_shl(sign_shift).cast_signed().wrapping_shr(sign_shift).cast_unsigned()
        & width_mask(width_shift(!word_form))
}

#[must_use]
pub const fn bitfield_shifts(wide: bool, rotation: u32, last_bit: u32) -> Shifts {
    let left = SIGN_BIT - last_bit;
    if last_bit >= rotation {
        return Shifts {
            left,
            right: left + rotation,
            rotate: 0,
            field: width_mask(REGISTER_BITS - (last_bit - rotation + 1)),
        };
    }
    let datasize = if wide { REGISTER_BITS } else { NARROW_SHIFT };
    let rotate = datasize - rotation;
    Shifts { left, right: left, rotate, field: width_mask(REGISTER_BITS - (last_bit + 1)) << rotate }
}

#[must_use]
pub const fn ubfm(value: u64, shifts: Shifts) -> u64 {
    value.wrapping_shl(shifts.left).wrapping_shr(shifts.right).wrapping_shl(shifts.rotate)
}

#[must_use]
pub const fn sbfm(value: u64, shifts: Shifts, narrow_shift: u32) -> u64 {
    let signed = value.wrapping_shl(shifts.left).cast_signed().wrapping_shr(shifts.right).cast_unsigned();
    signed.wrapping_shl(shifts.rotate) & width_mask(narrow_shift)
}

#[must_use]
pub const fn bfm(destination: u64, value: u64, shifts: Shifts, narrow_shift: u32) -> u64 {
    ((destination & !shifts.field) | ubfm(value, shifts)) & width_mask(narrow_shift)
}

#[must_use]
pub const fn bitfield(
    wide: bool,
    opc: u32,
    (destination, source): (u64, u64),
    (rotation, stop): (u32, u32),
) -> u64 {
    let shifts = bitfield_shifts(wide, rotation, stop);
    let narrow_shift = width_shift(wide);
    match opc {
        BITFIELD_SBFM => sbfm(source, shifts, narrow_shift),
        BITFIELD_BFM => bfm(destination, source, shifts, narrow_shift),
        _ => ubfm(source, shifts),
    }
}

#[must_use]
pub const fn extr(high: u64, low: u64, lsb: u32, narrow_shift: u32) -> u64 {
    let mask = width_mask(narrow_shift);
    let joined = (low & mask) | (high.wrapping_shl(narrow_shift) & !mask);
    if lsb == 0 {
        return joined & mask;
    }
    (joined.wrapping_shr(lsb) | high.wrapping_shl(REGISTER_BITS - lsb)) & mask
}

#[must_use]
pub const fn udiv(wide: bool, a: u64, b: u64) -> u64 {
    let mask = width_mask(width_shift(wide));
    let divisor = b & mask;
    match (a & mask).checked_div(divisor) {
        Some(quotient) => quotient,
        None => 0,
    }
}

#[must_use]
pub const fn sdiv(wide: bool, a: u64, b: u64) -> u64 {
    let mask = width_mask(width_shift(wide));
    let (dividend, divisor) = (a & mask, b & mask);
    if divisor == 0 {
        return 0;
    }
    if wide {
        let (x, y) = (dividend.cast_signed(), divisor.cast_signed());
        return if y == -1 { 0_u64.wrapping_sub(dividend) } else { x.wrapping_div(y).cast_unsigned() };
    }
    let (x, y) = (low_word(dividend).cast_signed(), low_word(divisor).cast_signed());
    let quotient =
        if y == -1 { 0_u32.wrapping_sub(low_word(dividend)) } else { x.wrapping_div(y).cast_unsigned() };
    quotient as u64
}

#[must_use]
pub const fn rbit(wide: bool, a: u64) -> u64 {
    if wide { a.reverse_bits() } else { low_word(a).reverse_bits() as u64 }
}

#[must_use]
pub const fn rev16(wide: bool, a: u64) -> u64 {
    ((a.wrapping_shr(BYTE_BITS) & HALF_BYTES) | (a & HALF_BYTES).wrapping_shl(BYTE_BITS))
        & width_mask(width_shift(wide))
}

#[must_use]
pub const fn rev32(wide: bool, a: u64) -> u64 {
    if wide { a.swap_bytes().rotate_right(NARROW_SHIFT) } else { low_word(a).swap_bytes() as u64 }
}

#[must_use]
pub const fn rev64(a: u64) -> u64 {
    a.swap_bytes()
}

#[must_use]
pub const fn clz(wide: bool, a: u64) -> u64 {
    if wide { a.leading_zeros() as u64 } else { low_word(a).leading_zeros() as u64 }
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
pub const fn madd(wide: bool, accumulator: u64, n: u64, m: u64, subtract: bool) -> u64 {
    let product = n.wrapping_mul(m) ^ all(bit(subtract));
    accumulator.wrapping_add(product).wrapping_add(bit(subtract)) & width_mask(width_shift(wide))
}

const fn widen_word(value: u64, extend: u64) -> u64 {
    value.wrapping_shl(NARROW_SHIFT).cast_signed().wrapping_shr(NARROW_SHIFT).cast_unsigned() & extend
}

#[must_use]
pub const fn maddl(accumulator: u64, n: u64, m: u64, subtract: bool, signed: bool) -> u64 {
    let extend = width_mask(width_shift(signed));
    let product = widen_word(n, extend).wrapping_mul(widen_word(m, extend)) ^ all(bit(subtract));
    accumulator.wrapping_add(product).wrapping_add(bit(subtract))
}

const fn limbs_of(value: u64) -> [u64; LIMBS as usize] {
    let mut limbs = [0_u64; LIMBS as usize];
    let mut index = 0;
    while index < LIMBS {
        limbs[index as usize] = value.wrapping_shr(LIMB_BITS.wrapping_mul(index)) & LIMB_MASK;
        index = index.wrapping_add(1);
    }
    limbs
}

const fn column_sums(left: &[u64; LIMBS as usize], right: &[u64; LIMBS as usize]) -> [u64; COLUMNS as usize] {
    let mut sums = [0_u64; COLUMNS as usize];
    let mut first = 0;
    while first < LIMBS {
        let mut second = 0;
        while second < LIMBS {
            let column = first.wrapping_add(second) as usize;
            sums[column] =
                sums[column].wrapping_add(left[first as usize].wrapping_mul(right[second as usize]));
            second = second.wrapping_add(1);
        }
        first = first.wrapping_add(1);
    }
    sums
}

#[must_use]
pub const fn umulh(a: u64, b: u64) -> u64 {
    let sums = column_sums(&limbs_of(a), &limbs_of(b));
    let mut carry = 0_u64;
    let mut high = 0_u64;
    let mut column = 0;
    while column < COLUMNS {
        let total = sums[column as usize].wrapping_add(carry);
        carry = total.wrapping_shr(LIMB_BITS);
        if column >= HIGH_FIRST_COLUMN {
            let place = LIMB_BITS.wrapping_mul(column.wrapping_sub(HIGH_FIRST_COLUMN));
            high |= (total & LIMB_MASK).wrapping_shl(place);
        }
        column = column.wrapping_add(1);
    }
    high
}

#[must_use]
pub const fn smulh(a: u64, b: u64) -> u64 {
    let mut high = umulh(a, b);
    if a.cast_signed() < 0 {
        high = high.wrapping_sub(b);
    }
    if b.cast_signed() < 0 {
        high = high.wrapping_sub(a);
    }
    high
}
