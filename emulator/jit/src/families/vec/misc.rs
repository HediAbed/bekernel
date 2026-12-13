use kwemu_state::field::{Bit, Field};

use super::common::{LANE_BYTES_U8, SECOND_SOURCE_BASE, U, flag, fp_key, pick, regs3};
use super::kind::{Kind, LANE_BYTES, V};
use super::opcode::{
    ABS, ADD, CONVERT_S, CONVERT_U, EQ, GE_S, GT_S, LE_S, LT_S, MAX_S, MAX_U, MIN_S, MIN_U, NEG, NOT, POPCNT,
    TRUNC_S, TRUNC_U, float,
};
use super::select::{SHUF_VN_VN, SIZE_B, SIZE_D, SIZE_S};

const OPCODE: Field = Field::new(16, 12);
const FP_A: Bit = Bit::new(23);
const FP_DOUBLE: Bit = Bit::new(22);
const ACROSS_ADD: u32 = 0b11011;
const ACROSS_MAX: u32 = 0b01010;
const ACROSS_MIN: u32 = 0b11010;
const REVERSE_64: u32 = 0b00000;
const REVERSE_16: u32 = 0b00001;
const COUNT_NOT: u32 = 0b00101;
const COMPARE_GT_ZERO: u32 = 0b01000;
const COMPARE_EQ_ZERO: u32 = 0b01001;
const COMPARE_LT_ZERO: u32 = 0b01010;
const ABS_NEG: u32 = 0b01011;
const NARROW_EXTRACT: u32 = 0b10010;
const CONTAINER_16: u8 = 1;
const CONTAINER_32: u8 = 2;
const CONTAINER_64: u8 = 3;
const NARROW_HALF_BYTES: u8 = 8;
const WIDE_PER_NARROW: u8 = 2;
const KEY_FABS: u32 = fp_key(0, 1, 0b01111);
const KEY_FNEG: u32 = fp_key(1, 1, 0b01111);
const KEY_FSQRT: u32 = fp_key(1, 1, 0b11111);
const KEY_FCMGT0: u32 = fp_key(0, 1, 0b01100);
const KEY_FCMEQ0: u32 = fp_key(0, 1, 0b01101);
const KEY_FCMLT0: u32 = fp_key(0, 1, 0b01110);
const KEY_FCMGE0: u32 = fp_key(1, 1, 0b01100);
const KEY_FCMLE0: u32 = fp_key(1, 1, 0b01101);
const KEY_SCVTF: u32 = fp_key(0, 0, 0b11101);
const KEY_UCVTF: u32 = fp_key(1, 0, 0b11101);
const KEY_FCVTZS: u32 = fp_key(0, 1, 0b11011);
const KEY_FCVTZU: u32 = fp_key(1, 1, 0b11011);

pub fn across(raw: u32) -> Option<V> {
    let mut v = regs3(raw, Kind::Across);
    let unsigned = U.is_set(raw);
    let z = v.size;
    if z == SIZE_D || (z == SIZE_S && !v.q) {
        return None;
    }
    v.code = match OPCODE.get(raw) {
        ACROSS_ADD => {
            if unsigned {
                return None;
            }
            pick(&ADD, z)
        }
        ACROSS_MAX => {
            if unsigned {
                pick(&MAX_U, z)
            } else {
                pick(&MAX_S, z)
            }
        }
        ACROSS_MIN => {
            if unsigned {
                pick(&MIN_U, z)
            } else {
                pick(&MIN_S, z)
            }
        }
        _ => return None,
    };
    Some(v)
}

pub fn misc(raw: u32) -> Option<V> {
    let mut v = regs3(raw, Kind::Un);
    let unsigned = U.is_set(raw);
    let opcode = OPCODE.get(raw);
    match opcode {
        REVERSE_64 | REVERSE_16 => reverse(&mut v, opcode == REVERSE_16, unsigned)?,
        COUNT_NOT => {
            if v.size != SIZE_B {
                return None;
            }
            v.code = if unsigned { NOT } else { POPCNT };
        }
        COMPARE_GT_ZERO | COMPARE_EQ_ZERO | COMPARE_LT_ZERO | ABS_NEG => {
            compare_with_zero(&mut v, opcode, unsigned)?;
        }
        NARROW_EXTRACT => {
            if unsigned || v.size == SIZE_D {
                return None;
            }
            v.k = Kind::Narrow;
            narrow_lanes(&mut v);
        }
        _ => return misc_fp(raw),
    }
    Some(v)
}

fn reverse(v: &mut V, sixteen: bool, unsigned: bool) -> Option<()> {
    if sixteen && unsigned {
        return None;
    }
    let container = if sixteen {
        CONTAINER_16
    } else if unsigned {
        CONTAINER_32
    } else {
        CONTAINER_64
    };
    if v.size >= container {
        return None;
    }
    v.k = Kind::Shuf;
    v.x = SHUF_VN_VN;
    v.idx = reverse_lanes(v.size, container.wrapping_sub(v.size));
    Some(())
}

fn reverse_lanes(size: u8, container_shift: u8) -> [u8; LANE_BYTES] {
    let element_bytes = 1_u8.wrapping_shl(u32::from(size));
    let per_container = 1_u8.wrapping_shl(u32::from(container_shift));
    let mut lanes = [0; LANE_BYTES];
    let mut position = 0;
    while position < LANE_BYTES_U8 {
        let element = position / element_bytes;
        lanes[usize::from(position)] = (element ^ per_container.wrapping_sub(1))
            .wrapping_mul(element_bytes)
            .wrapping_add(position % element_bytes);
        position = position.wrapping_add(1);
    }
    lanes
}

fn compare_with_zero(v: &mut V, opcode: u32, unsigned: bool) -> Option<()> {
    if v.size == SIZE_D && !v.q {
        return None;
    }
    let z = v.size;
    v.k = Kind::Cmz;
    match opcode {
        COMPARE_GT_ZERO => v.code = if unsigned { pick(&GE_S, z) } else { pick(&GT_S, z) },
        COMPARE_EQ_ZERO => v.code = if unsigned { pick(&LE_S, z) } else { pick(&EQ, z) },
        COMPARE_LT_ZERO => {
            if unsigned {
                return None;
            }
            v.code = pick(&LT_S, z);
        }
        _ => {
            v.k = Kind::Un;
            v.code = if unsigned { pick(&NEG, z) } else { pick(&ABS, z) };
        }
    }
    Some(())
}

pub fn narrow_lanes(v: &mut V) {
    let element_bytes = 1_u8.wrapping_shl(u32::from(v.size));
    let mut j = 0;
    while j < NARROW_HALF_BYTES {
        let source = (j / element_bytes)
            .wrapping_mul(WIDE_PER_NARROW)
            .wrapping_mul(element_bytes)
            .wrapping_add(j % element_bytes);
        let (low, high) = if v.q { (j, SECOND_SOURCE_BASE.wrapping_add(source)) } else { (source, source) };
        v.idx[usize::from(j)] = low;
        v.idx[usize::from(NARROW_HALF_BYTES.wrapping_add(j))] = high;
        j = j.wrapping_add(1);
    }
}

fn misc_fp(raw: u32) -> Option<V> {
    let mut v = regs3(raw, Kind::Un);
    let double = FP_DOUBLE.is_set(raw);
    if double && !v.q {
        return None;
    }
    v.imm = u64::from(raw);
    v.size = if double { SIZE_D } else { SIZE_S };
    let unsigned = U.is_set(raw);
    let key = fp_key(U.value(raw), FP_A.value(raw), OPCODE.get(raw));
    let f = float(double);
    match key {
        KEY_FABS => v.code = f.abs,
        KEY_FNEG => v.code = f.neg,
        KEY_FSQRT => (v.k, v.code) = (Kind::FpSqrt, f.sqrt),
        KEY_FCMGT0 => (v.k, v.code) = (Kind::FpCmp0, f.gt),
        KEY_FCMEQ0 => (v.k, v.code) = (Kind::FpCmp0, f.eq),
        KEY_FCMLT0 => (v.k, v.code) = (Kind::FpCmp0, f.lt),
        KEY_FCMGE0 => (v.k, v.code) = (Kind::FpCmp0, f.ge),
        KEY_FCMLE0 => (v.k, v.code) = (Kind::FpCmp0, f.le),
        KEY_SCVTF | KEY_UCVTF => {
            if double {
                return None;
            }
            v.k = Kind::FpCvtf;
            v.x = flag(unsigned);
            v.code = if unsigned { CONVERT_U } else { CONVERT_S };
        }
        KEY_FCVTZS | KEY_FCVTZU => {
            if double {
                return None;
            }
            v.k = Kind::FpCvtz;
            v.x = flag(unsigned);
            v.code = if unsigned { TRUNC_U } else { TRUNC_S };
        }
        _ => return None,
    }
    Some(v)
}
