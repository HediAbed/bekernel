use kwemu_state::field::{Bit, Field};

use super::common::{Q, U, broadcast_lanes, extension_row, field_u8, flag, pick, pick_wide, regs3};
use super::kind::{Kind, V};
use super::opcode::{ADD, EXTEND, EXTMUL, MUL, SUB, float};
use super::select::{
    FP_MLA_ADD, FP_MLA_SUB, FP_MUL, LONG_ADDSUB_LONG, LONG_ADDSUB_WIDE, LONG_MLAL, LONG_MLSL, LONG_MULL,
    PMULL_HIGH, PMULL_LOW, SIZE_D, SIZE_H, SIZE_S,
};
use kwemu_state::isa::Feature;

const OPCODE_DIFF: Field = Field::new(15, 12);
const OPCODE_ELEMENT: Field = Field::new(15, 12);
const ELEMENT_H: Bit = Bit::new(11);
const ELEMENT_L: Bit = Bit::new(21);
const ELEMENT_M: Bit = Bit::new(20);
const RM_LOW: Field = Field::new(19, 16);
const FP_A: Bit = Bit::new(23);
const FP_DOUBLE: Bit = Bit::new(22);
const DIFF_ADD_LONG: u32 = 0b0000;
const DIFF_ADD_WIDE: u32 = 0b0001;
const DIFF_SUB_LONG: u32 = 0b0010;
const DIFF_SUB_WIDE: u32 = 0b0011;
const DIFF_MLAL: u32 = 0b1000;
const DIFF_MLSL: u32 = 0b1010;
const DIFF_MULL: u32 = 0b1100;
const DIFF_PMULL: u32 = 0b1110;
const DIFF_WIDE_BIT: u32 = 1;
const DIFF_SUBTRACT_BIT: u32 = 2;
const ELEMENT_FMLA: u32 = 0b0001;
const ELEMENT_FMLS: u32 = 0b0101;
const ELEMENT_FMUL: u32 = 0b1001;
const ELEMENT_MLA: u32 = 0b0000;
const ELEMENT_MLS: u32 = 0b0100;
const ELEMENT_MUL: u32 = 0b1000;
const ELEMENT_MLAL: u32 = 0b0010;
const ELEMENT_MLSL: u32 = 0b0110;
const ELEMENT_MULL: u32 = 0b1010;
const SINGLE_ELEMENT_BYTES: u8 = 4;
const DOUBLE_ELEMENT_BYTES: u8 = 8;
const H_SHIFT_HALF: u32 = 2;
const H_SHIFT_SINGLE: u32 = 1;
const L_SHIFT_HALF: u32 = 1;

pub fn three_diff(raw: u32) -> Option<V> {
    let mut v = regs3(raw, Kind::Long);
    let unsigned = U.is_set(raw);
    let z = v.size;
    let opcode = OPCODE_DIFF.get(raw);
    if opcode == DIFF_PMULL {
        if unsigned || z != SIZE_D {
            return None;
        }
        v.k = Kind::Pmull;
        v.x = if v.q { PMULL_HIGH } else { PMULL_LOW };
        v.feat = Some(Feature::Pmull);
        return Some(v);
    }
    if z == SIZE_D {
        return None;
    }
    let row = extension_row(v.q, unsigned);
    let wide = z.wrapping_add(1);
    match opcode {
        DIFF_MULL | DIFF_MLAL | DIFF_MLSL => {
            v.x = match opcode {
                DIFF_MULL => LONG_MULL,
                DIFF_MLAL => LONG_MLAL,
                _ => LONG_MLSL,
            };
            v.code = pick_wide(&EXTMUL, z, row);
            v.code2 = if opcode == DIFF_MLSL { pick(&SUB, wide) } else { pick(&ADD, wide) };
        }
        DIFF_ADD_LONG | DIFF_SUB_LONG | DIFF_ADD_WIDE | DIFF_SUB_WIDE => {
            v.x = if opcode & DIFF_WIDE_BIT == 0 { LONG_ADDSUB_LONG } else { LONG_ADDSUB_WIDE };
            v.code = pick_wide(&EXTEND, z, row);
            v.code2 = if opcode & DIFF_SUBTRACT_BIT != 0 { pick(&SUB, wide) } else { pick(&ADD, wide) };
        }
        _ => return None,
    }
    Some(v)
}

pub fn by_element(raw: u32) -> Option<V> {
    let mut v = regs3(raw, Kind::Mla);
    let unsigned = U.is_set(raw);
    let opcode = OPCODE_ELEMENT.get(raw);
    if matches!(opcode, ELEMENT_FMLA | ELEMENT_FMLS | ELEMENT_FMUL) {
        return by_element_fp(raw, v, opcode);
    }
    let z = v.size;
    let h = flag(ELEMENT_H.is_set(raw));
    let l = flag(ELEMENT_L.is_set(raw));
    let index = match z {
        SIZE_H => {
            v.m = field_u8(RM_LOW, raw);
            (h << H_SHIFT_HALF) | (l << L_SHIFT_HALF) | flag(ELEMENT_M.is_set(raw))
        }
        SIZE_S => (h << H_SHIFT_SINGLE) | l,
        _ => return None,
    };
    v.bc = true;
    v.bidx = broadcast_lanes(index, 1_u8.wrapping_shl(u32::from(z)));
    let row = extension_row(v.q, unsigned);
    let wide = z.wrapping_add(1);
    match opcode {
        ELEMENT_MLA | ELEMENT_MLS => {
            if !unsigned {
                return None;
            }
            v.code = pick(&MUL, z);
            v.code2 = if opcode == ELEMENT_MLA { pick(&ADD, z) } else { pick(&SUB, z) };
        }
        ELEMENT_MUL => {
            if unsigned {
                return None;
            }
            v.k = Kind::Bin;
            v.code = pick(&MUL, z);
        }
        ELEMENT_MLAL | ELEMENT_MLSL | ELEMENT_MULL => {
            v.k = Kind::Long;
            v.x = match opcode {
                ELEMENT_MULL => LONG_MULL,
                ELEMENT_MLAL => LONG_MLAL,
                _ => LONG_MLSL,
            };
            v.code = pick_wide(&EXTMUL, z, row);
            v.code2 = if opcode == ELEMENT_MLSL { pick(&SUB, wide) } else { pick(&ADD, wide) };
        }
        _ => return None,
    }
    Some(v)
}

fn by_element_fp(raw: u32, mut v: V, opcode: u32) -> Option<V> {
    let h = flag(ELEMENT_H.is_set(raw));
    let l = flag(ELEMENT_L.is_set(raw));
    let double = FP_DOUBLE.is_set(raw);
    if U.is_set(raw) || !FP_A.is_set(raw) {
        return None;
    }
    if double && (l != 0 || !Q.is_set(raw)) {
        return None;
    }
    let (index, element_bytes) =
        if double { (h, DOUBLE_ELEMENT_BYTES) } else { ((h << H_SHIFT_SINGLE) | l, SINGLE_ELEMENT_BYTES) };
    v.imm = u64::from(raw);
    v.size = if double { SIZE_D } else { SIZE_S };
    v.bc = true;
    v.bidx = broadcast_lanes(index, element_bytes);
    if opcode == ELEMENT_FMUL {
        v.k = Kind::FpBin;
        v.x = FP_MUL;
        v.code = float(double).mul;
    } else {
        if double {
            return None;
        }
        v.k = Kind::FpMla;
        v.x = if opcode == ELEMENT_FMLS { FP_MLA_SUB } else { FP_MLA_ADD };
    }
    Some(v)
}
