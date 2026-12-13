use kwemu_exec::families::simd::{expand_modified_immediate, extract_bytes, permute_sized};
use kwemu_exec::shared::quad_lanes::{HALF_COUNT, from_bytes, to_bytes};
use kwemu_state::field::{Bit, Field, low_byte};

use super::common::{LANE_BYTES_U8, Q, SECOND_SOURCE_BASE, broadcast_lanes, flag, regs3};
use super::kind::{Kind, LANE_BYTES, V};
use super::opcode::{EXTRACT_S, REPLACE};
use super::select::{
    IMMLOG_BIC, IMMLOG_ORR, SHUF_VD_VN, SHUF_VN_VM, SHUF_VN_VN, SHUF_VN_ZERO, SIZE_B, SIZE_D, SIZE_S,
};

const IMM5: Field = Field::new(20, 16);
const IMM4: Field = Field::new(14, 11);
const COPY_OP: Bit = Bit::new(29);
const SCALAR_COPY_MASK: u32 = 0xdfe0_8400;
const SCALAR_COPY_VALUE: u32 = 0x5e00_0400;
const COPY_MASK: u32 = 0x9fe0_8400;
const COPY_VALUE: u32 = 0x0e00_0400;
const TABLE_MASK: u32 = 0xbf20_8c00;
const TABLE_VALUE: u32 = 0x0e00_0000;
const PERMUTE_VALUE: u32 = 0x0e00_0800;
const EXTRACT_MASK: u32 = 0xbf20_8400;
const EXTRACT_VALUE: u32 = 0x2e00_0000;
const IMMEDIATE_MASK: u32 = 0x9ff8_0400;
const IMMEDIATE_VALUE: u32 = 0x0f00_0400;
const LOGICAL_MASK: u32 = 0x9f20_fc00;
const LOGICAL_VALUE: u32 = 0x0e20_1c00;
const LOW_NIBBLE: u32 = 15;
const COPY_DUP_ELEMENT: u32 = 0b0000;
const COPY_INS_GENERAL: u32 = 0b0011;
const COPY_SMOV: u32 = 0b0101;
const SCALAR_COPY_RESERVED: Field = Field::new(14, 11);
const TABLE_LENGTH: Field = Field::new(14, 13);
const TABLE_EXTENDS: Bit = Bit::new(12);
const PERMUTE_OPCODE: Field = Field::new(14, 12);
const PERMUTE_KIND_MASK: u32 = 3;
const EXTRACT_NARROW_LIMIT: u32 = 8;
const IMMEDIATE_HALF_PRECISION: Bit = Bit::new(11);
const CMODE: Field = Field::new(15, 12);
const IMM8_HIGH: Field = Field::new(18, 16);
const IMM8_LOW: Field = Field::new(9, 5);
const IMM8_HIGH_SHIFT: u32 = 5;
const CMODE_LOW_BIT: u32 = 1;
const CMODE_MSL_FIRST: u32 = 12;
const LOGICAL_OP_HIGH: Bit = Bit::new(29);
const LOGICAL_OP_SHIFT: u32 = 2;
const LOGICAL_KIND: Field = Field::new(23, 22);
const LOGICAL_FIRST_SELECT: u32 = 5;
const FIRST_NUMBER: u8 = 1;
const SECOND_NUMBER: u8 = 17;
const ZERO_NUMBER: u8 = 0;

pub fn decode(raw: u32) -> Option<V> {
    let v = regs3(raw, Kind::Shuf);
    if raw & SCALAR_COPY_MASK == SCALAR_COPY_VALUE {
        return duplicate_scalar(raw, v);
    }
    if raw & COPY_MASK == COPY_VALUE {
        return copy(raw, v);
    }
    if raw & TABLE_MASK == TABLE_VALUE {
        return table(raw, v);
    }
    if raw & TABLE_MASK == PERMUTE_VALUE {
        return permute(raw, v);
    }
    if raw & EXTRACT_MASK == EXTRACT_VALUE {
        return extract(raw, v);
    }
    if raw & IMMEDIATE_MASK == IMMEDIATE_VALUE {
        return modified_immediate(raw, v);
    }
    if raw & LOGICAL_MASK == LOGICAL_VALUE {
        return bit_select(raw, v);
    }
    None
}

struct Element {
    size: u8,
    bytes: u8,
    index: u8,
}

fn element_of(imm5: u32) -> Element {
    let size = imm5.trailing_zeros();
    Element {
        size: low_byte(size),
        bytes: 1_u8.wrapping_shl(size),
        index: low_byte(imm5.wrapping_shr(size.wrapping_add(1))),
    }
}

fn duplicate_scalar(raw: u32, mut v: V) -> Option<V> {
    let imm5 = IMM5.get(raw);
    if COPY_OP.is_set(raw) || SCALAR_COPY_RESERVED.get(raw) != 0 || imm5 & LOW_NIBBLE == 0 {
        return None;
    }
    let e = element_of(imm5);
    v.x = SHUF_VN_ZERO;
    v.q = true;
    let mut position = 0;
    while position < LANE_BYTES_U8 {
        v.idx[usize::from(position)] = if position < e.bytes {
            e.index.wrapping_mul(e.bytes).wrapping_add(position)
        } else {
            SECOND_SOURCE_BASE
        };
        position = position.wrapping_add(1);
    }
    Some(v)
}

fn copy(raw: u32, mut v: V) -> Option<V> {
    let imm5 = IMM5.get(raw);
    if imm5 & LOW_NIBBLE == 0 {
        return None;
    }
    let e = element_of(imm5);
    let imm4 = IMM4.get(raw);
    if COPY_OP.is_set(raw) {
        if !v.q {
            return None;
        }
        v.x = SHUF_VD_VN;
        insert_element(&mut v, &e, low_byte(imm4.wrapping_shr(u32::from(e.size))));
        return Some(v);
    }
    match imm4 {
        COPY_DUP_ELEMENT => {
            if e.size == SIZE_D && !v.q {
                return None;
            }
            v.x = SHUF_VN_VN;
            v.idx = broadcast_lanes(e.index, e.bytes);
        }
        COPY_INS_GENERAL => {
            if !v.q || e.size == SIZE_D {
                return None;
            }
            v.k = Kind::Insx;
            v.code = REPLACE[usize::from(e.size)];
            v.sh = e.index;
        }
        COPY_SMOV => {
            if e.size == SIZE_D || (e.size == SIZE_S && !v.q) {
                return None;
            }
            v.k = Kind::Smov;
            v.code = EXTRACT_S[usize::from(e.size)];
            v.sh = e.index;
            v.x = flag(v.q);
        }
        _ => return None,
    }
    Some(v)
}

fn insert_element(v: &mut V, e: &Element, source: u8) {
    let mut position = 0;
    while position < LANE_BYTES_U8 {
        v.idx[usize::from(position)] = if position / e.bytes == e.index {
            SECOND_SOURCE_BASE.wrapping_add(source.wrapping_mul(e.bytes)).wrapping_add(position % e.bytes)
        } else {
            position
        };
        position = position.wrapping_add(1);
    }
}

fn table(raw: u32, mut v: V) -> Option<V> {
    if v.size != SIZE_B {
        return None;
    }
    v.k = Kind::Tbl;
    v.sh = low_byte(TABLE_LENGTH.get(raw).wrapping_add(1));
    v.x = flag(TABLE_EXTENDS.is_set(raw));
    Some(v)
}

fn permute(raw: u32, mut v: V) -> Option<V> {
    let opcode = PERMUTE_OPCODE.get(raw);
    if opcode & PERMUTE_KIND_MASK == 0 || (v.size == SIZE_D && !v.q) {
        return None;
    }
    let first = numbered(FIRST_NUMBER);
    let second = numbered(SECOND_NUMBER);
    let moved = permute_sized(u32::from(v.size), opcode, v.q, &first, &second);
    from_numbered(&mut v, moved);
    Some(v)
}

fn extract(raw: u32, mut v: V) -> Option<V> {
    let imm4 = IMM4.get(raw);
    if v.size != SIZE_B || (!v.q && imm4 >= EXTRACT_NARROW_LIMIT) {
        return None;
    }
    let moved = extract_bytes(v.q, imm4, numbered(FIRST_NUMBER), numbered(SECOND_NUMBER));
    from_numbered(&mut v, moved);
    Some(v)
}

fn numbered(first: u8) -> [u64; HALF_COUNT] {
    let mut bytes = [0; LANE_BYTES];
    let mut position = 0;
    while position < LANE_BYTES_U8 {
        bytes[usize::from(position)] = first.wrapping_add(position);
        position = position.wrapping_add(1);
    }
    from_bytes(bytes)
}

fn from_numbered(v: &mut V, moved: [u64; HALF_COUNT]) {
    let bytes = to_bytes(moved);
    let mut position = 0;
    while position < LANE_BYTES {
        let number = bytes[position];
        v.idx[position] = if number == ZERO_NUMBER { 0 } else { number.wrapping_sub(FIRST_NUMBER) };
        position = position.wrapping_add(1);
    }
    v.x = SHUF_VN_VM;
}

fn modified_immediate(raw: u32, mut v: V) -> Option<V> {
    if IMMEDIATE_HALF_PRECISION.is_set(raw) {
        return None;
    }
    let cmode = CMODE.get(raw);
    if !(cmode & CMODE_LOW_BIT == 1 && cmode < CMODE_MSL_FIRST) {
        return None;
    }
    let op = COPY_OP.is_set(raw);
    let imm8 = (IMM8_HIGH.get(raw) << IMM8_HIGH_SHIFT) | IMM8_LOW.get(raw);
    v.k = Kind::Immlog;
    v.x = if op { IMMLOG_BIC } else { IMMLOG_ORR };
    v.imm = expand_modified_immediate(op, cmode, imm8, Q.is_set(raw))?;
    Some(v)
}

fn bit_select(raw: u32, mut v: V) -> Option<V> {
    let op = (LOGICAL_OP_HIGH.value(raw) << LOGICAL_OP_SHIFT) | LOGICAL_KIND.get(raw);
    if op < LOGICAL_FIRST_SELECT {
        return None;
    }
    v.k = Kind::Bsl;
    v.x = low_byte(op.wrapping_sub(LOGICAL_FIRST_SELECT));
    Some(v)
}
