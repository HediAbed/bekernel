use kwemu_state::field::{Field, low_byte, ones};
use kwemu_state::operand::replicate;

use super::common::{Q, U, extension_row, pick, pick_wide, regs3};
use super::kind::{Kind, V};
use super::misc::narrow_lanes;
use super::opcode::{ADD, EXTEND, SHL, SHR_S, SHR_U};
use super::select::{SHIFT_ZERO_RESULT, SIZE_D, SRI_BY_ELEMENT_SIZE};

const IMMH: Field = Field::new(22, 19);
const IMMH_IMMB: Field = Field::new(22, 16);
const OPCODE: Field = Field::new(15, 11);
const SHIFT_RIGHT: u32 = 0b00000;
const SHIFT_RIGHT_ACCUMULATE: u32 = 0b00010;
const SHIFT_RIGHT_INSERT: u32 = 0b01000;
const SHIFT_LEFT: u32 = 0b01010;
const SHIFT_LEFT_LONG: u32 = 0b10100;
const SHIFT_RIGHT_NARROW: u32 = 0b10000;
const IMMH_TOP_BIT: u32 = 31;
const MIN_ELEMENT_BITS: u32 = 8;
const DOUBLE_ELEMENT: u32 = 2;

struct Amounts {
    esize: u32,
    right: u32,
    left: u32,
}

fn amounts(raw: u32, size: u8) -> Amounts {
    let esize = MIN_ELEMENT_BITS.wrapping_shl(u32::from(size));
    let immhb = IMMH_IMMB.get(raw);
    Amounts {
        esize,
        right: DOUBLE_ELEMENT.wrapping_mul(esize).wrapping_sub(immhb),
        left: immhb.wrapping_sub(esize),
    }
}

pub fn shift_imm(raw: u32, scalar: bool) -> Option<V> {
    let mut v = regs3(raw, Kind::Shift);
    let immh = IMMH.get(raw);
    if immh == 0 {
        return None;
    }
    v.size = low_byte(IMMH_TOP_BIT.wrapping_sub(immh.leading_zeros()));
    let a = amounts(raw, v.size);
    match OPCODE.get(raw) {
        opcode @ (SHIFT_RIGHT | SHIFT_RIGHT_ACCUMULATE | SHIFT_RIGHT_INSERT | SHIFT_LEFT) => {
            in_place(&mut v, raw, opcode, &a, scalar)?;
        }
        SHIFT_LEFT_LONG => {
            if scalar || v.size == SIZE_D {
                return None;
            }
            v.k = Kind::Shll;
            v.code = pick_wide(&EXTEND, v.size, extension_row(v.q, U.is_set(raw)));
            v.code2 = pick(&SHL, v.size.wrapping_add(1));
            v.sh = low_byte(a.left);
        }
        SHIFT_RIGHT_NARROW => {
            if scalar || U.is_set(raw) || v.size == SIZE_D {
                return None;
            }
            v.k = Kind::Narrow;
            v.code = pick(&SHR_U, v.size.wrapping_add(1));
            v.sh = low_byte(a.right);
            narrow_lanes(&mut v);
        }
        _ => return None,
    }
    Some(v)
}

fn in_place(v: &mut V, raw: u32, opcode: u32, a: &Amounts, scalar: bool) -> Option<()> {
    let z = v.size;
    let unsigned = U.is_set(raw);
    if scalar {
        if z != SIZE_D {
            return None;
        }
        v.q = false;
    } else if z == SIZE_D && !Q.is_set(raw) {
        return None;
    }
    let element_ones = ones(a.esize);
    match opcode {
        SHIFT_RIGHT | SHIFT_RIGHT_ACCUMULATE => {
            v.k = if opcode == SHIFT_RIGHT { Kind::Shift } else { Kind::Sra };
            v.code2 = pick(&ADD, z);
            if a.right == a.esize {
                if unsigned {
                    v.x = SHIFT_ZERO_RESULT;
                } else {
                    v.sh = low_byte(a.esize.wrapping_sub(1));
                }
            } else {
                v.sh = low_byte(a.right);
            }
            v.code = if unsigned { pick(&SHR_U, z) } else { pick(&SHR_S, z) };
        }
        SHIFT_RIGHT_INSERT => {
            if !unsigned {
                return None;
            }
            v.k = Kind::InsShift;
            v.code = pick(&SHR_U, z);
            v.sh = low_byte(a.right);
            if a.right == a.esize {
                v.x = SRI_BY_ELEMENT_SIZE;
            } else {
                v.imm = replicate(element_ones.wrapping_shr(a.right), a.esize);
            }
        }
        _ => {
            v.k = if unsigned { Kind::InsShift } else { Kind::Shift };
            v.code = pick(&SHL, z);
            v.sh = low_byte(a.left);
            v.imm = replicate(element_ones.wrapping_shl(a.left) & element_ones, a.esize);
        }
    }
    Some(())
}
