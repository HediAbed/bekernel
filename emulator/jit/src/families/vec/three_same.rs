use kwemu_state::field::{Bit, Field};

use super::common::{U, flag, fp_key, pick, regs3};
use super::kind::{Kind, V};
use super::opcode::{ADD, AVGR_U, EQ, GE_S, GE_U, GT_S, GT_U, MAX_S, MAX_U, MIN_S, MIN_U, MUL, SUB, float};
use super::select::{FP_ADD, FP_DIV, FP_MLA_ADD, FP_MLA_SUB, FP_MUL, FP_SUB, SIZE_D, SIZE_H, SIZE_S};

const OPCODE: Field = Field::new(15, 11);
const FP_OPCODES_FROM: u32 = 0b11000;
const ADD_SUB: u32 = 0b10000;
const SHIFT_BY_REGISTER: u32 = 0b01000;
const CMTST_CMEQ: u32 = 0b10001;
const COMPARE_GT: u32 = 0b00110;
const COMPARE_GE: u32 = 0b00111;
const MAXIMUM: u32 = 0b01100;
const MINIMUM: u32 = 0b01101;
const MULTIPLY: u32 = 0b10011;
const MULTIPLY_ACCUMULATE: u32 = 0b10010;
const AVERAGE: u32 = 0b00010;
const PAIR_MAX: u32 = 0b10100;
const PAIR_MIN: u32 = 0b10101;
const PAIR_ADD: u32 = 0b10111;

const FP_A: Bit = Bit::new(23);
const FP_DOUBLE: Bit = Bit::new(22);
const KEY_FADD: u32 = fp_key(0, 0, 0b11010);
const KEY_FSUB: u32 = fp_key(0, 1, 0b11010);
const KEY_FMUL: u32 = fp_key(1, 0, 0b11011);
const KEY_FDIV: u32 = fp_key(1, 0, 0b11111);
const KEY_FMAXNM: u32 = fp_key(0, 0, 0b11000);
const KEY_FMAX: u32 = fp_key(0, 0, 0b11110);
const KEY_FMINNM: u32 = fp_key(0, 1, 0b11000);
const KEY_FMIN: u32 = fp_key(0, 1, 0b11110);
const KEY_FMLA: u32 = fp_key(0, 0, 0b11001);
const KEY_FMLS: u32 = fp_key(0, 1, 0b11001);
const KEY_FCMEQ: u32 = fp_key(0, 0, 0b11100);
const KEY_FCMGE: u32 = fp_key(1, 0, 0b11100);
const KEY_FCMGT: u32 = fp_key(1, 1, 0b11100);

pub fn three_same(raw: u32, scalar: bool) -> Option<V> {
    let mut v = regs3(raw, Kind::Bin);
    let opcode = OPCODE.get(raw);
    if opcode >= FP_OPCODES_FROM {
        return if scalar { None } else { three_same_fp(raw) };
    }
    if scalar {
        if v.size != SIZE_D {
            return None;
        }
        v.q = false;
    } else if v.size == SIZE_D && !v.q {
        return None;
    }
    select(&mut v, raw, opcode, scalar)?;
    Some(v)
}

fn select(v: &mut V, raw: u32, opcode: u32, scalar: bool) -> Option<()> {
    let unsigned = U.is_set(raw);
    let z = v.size;
    match opcode {
        ADD_SUB => v.code = if unsigned { pick(&SUB, z) } else { pick(&ADD, z) },
        SHIFT_BY_REGISTER => {
            if z < SIZE_S {
                return None;
            }
            v.k = Kind::Shlreg;
            v.x = flag(!unsigned);
        }
        CMTST_CMEQ => {
            if unsigned {
                v.code = pick(&EQ, z);
            } else {
                v.k = Kind::Cmtst;
            }
        }
        COMPARE_GT | COMPARE_GE => compare(v, opcode == COMPARE_GE, unsigned),
        MAXIMUM | MINIMUM => {
            if scalar || z == SIZE_D {
                return None;
            }
            v.code = extremum(opcode == MAXIMUM, unsigned, z);
        }
        MULTIPLY | MULTIPLY_ACCUMULATE | AVERAGE => multiply(v, opcode, unsigned, scalar)?,
        PAIR_MAX | PAIR_MIN | PAIR_ADD => pairwise(v, opcode, unsigned, scalar)?,
        _ => return None,
    }
    Some(())
}

fn compare(v: &mut V, or_equal: bool, unsigned: bool) {
    let z = v.size;
    if unsigned && z == SIZE_D {
        v.k = Kind::Cmhu64;
        v.x = flag(or_equal);
        return;
    }
    v.code = match (unsigned, or_equal) {
        (true, true) => pick(&GE_U, z),
        (true, false) => pick(&GT_U, z),
        (false, true) => pick(&GE_S, z),
        (false, false) => pick(&GT_S, z),
    };
}

fn extremum(maximum: bool, unsigned: bool, z: u8) -> u32 {
    match (maximum, unsigned) {
        (true, true) => pick(&MAX_U, z),
        (true, false) => pick(&MAX_S, z),
        (false, true) => pick(&MIN_U, z),
        (false, false) => pick(&MIN_S, z),
    }
}

fn multiply(v: &mut V, opcode: u32, unsigned: bool, scalar: bool) -> Option<()> {
    let z = v.size;
    let wide_lanes = z == SIZE_H || z == SIZE_S;
    match opcode {
        MULTIPLY => {
            if scalar || unsigned || !wide_lanes {
                return None;
            }
            v.code = pick(&MUL, z);
        }
        MULTIPLY_ACCUMULATE => {
            if scalar || !wide_lanes {
                return None;
            }
            v.k = Kind::Mla;
            v.code = pick(&MUL, z);
            v.code2 = if unsigned { pick(&SUB, z) } else { pick(&ADD, z) };
        }
        _ => {
            if scalar || !unsigned || z > SIZE_H {
                return None;
            }
            v.code = pick(&AVGR_U, z);
        }
    }
    Some(())
}

fn pairwise(v: &mut V, opcode: u32, unsigned: bool, scalar: bool) -> Option<()> {
    if scalar {
        return None;
    }
    v.k = Kind::Pair;
    if opcode == PAIR_ADD {
        if unsigned {
            return None;
        }
        v.code = pick(&ADD, v.size);
        return Some(());
    }
    if v.size == SIZE_D {
        return None;
    }
    v.code = extremum(opcode == PAIR_MAX, unsigned, v.size);
    Some(())
}

fn three_same_fp(raw: u32) -> Option<V> {
    let mut v = regs3(raw, Kind::FpBin);
    let double = FP_DOUBLE.is_set(raw);
    if double && !v.q {
        return None;
    }
    v.imm = u64::from(raw);
    v.size = if double { SIZE_D } else { SIZE_S };
    let a = FP_A.is_set(raw);
    let key = fp_key(U.value(raw), FP_A.value(raw), OPCODE.get(raw));
    let f = float(double);
    match key {
        KEY_FADD => (v.x, v.code) = (FP_ADD, f.add),
        KEY_FSUB => (v.x, v.code) = (FP_SUB, f.sub),
        KEY_FMUL => (v.x, v.code) = (FP_MUL, f.mul),
        KEY_FDIV => (v.x, v.code) = (FP_DIV, f.div),
        KEY_FMAXNM | KEY_FMAX | KEY_FMINNM | KEY_FMIN => {
            v.k = Kind::FpMinmax;
            v.code = if a { f.min } else { f.max };
        }
        KEY_FMLA | KEY_FMLS => {
            if double {
                return None;
            }
            v.k = Kind::FpMla;
            v.x = if a { FP_MLA_SUB } else { FP_MLA_ADD };
        }
        KEY_FCMEQ => (v.k, v.code) = (Kind::FpCmp, f.eq),
        KEY_FCMGE => (v.k, v.code) = (Kind::FpCmp, f.ge),
        KEY_FCMGT => (v.k, v.code) = (Kind::FpCmp, f.gt),
        _ => return None,
    }
    Some(v)
}
