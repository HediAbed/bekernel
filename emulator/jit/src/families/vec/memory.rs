use kwemu_state::field::{Bit, Field, RT2, low_byte, sign_extend};

use super::common::{Q, field_u8, flag, regs3};
use super::kind::{Kind, V};
use super::select::{MEM_POST_IMMEDIATE, MEM_POST_REGISTER, SIZE_B, SIZE_D, SIZE_H, SIZE_S};

const PAIR_MASK: u32 = 0x3e00_0000;
const PAIR_VALUE: u32 = 0x2c00_0000;
const PAIR_OPC: Field = Field::new(31, 30);
const PAIR_RESERVED_OPC: u32 = 3;
const PAIR_INDEXING: Field = Field::new(24, 23);
const PAIR_OFFSET: Field = Field::new(21, 15);
const PAIR_OFFSET_BITS: u32 = 7;
const PAIR_SIZE_BASE: u32 = 2;
const LOAD: Bit = Bit::new(22);
const SINGLE_STRUCTURE: Bit = Bit::new(24);
const POST_INDEX: Bit = Bit::new(23);
const MULTIPLE_RESERVED_BIT: Bit = Bit::new(21);
const MULTIPLE_RESERVED_FIELD: Field = Field::new(21, 16);
const MULTIPLE_OPCODE: Field = Field::new(15, 12);
const ONE_REGISTER: u32 = 0b0111;
const TWO_REGISTERS: u32 = 0b1010;
const THREE_REGISTERS: u32 = 0b0110;
const FOUR_REGISTERS: u32 = 0b0010;
const SINGLE_RESERVED_FIELD: Field = Field::new(20, 16);
const SINGLE_OPCODE: Field = Field::new(15, 13);
const SINGLE_MULTI_STRUCTURE: Bit = Bit::new(21);
const SINGLE_S: Bit = Bit::new(12);
const SINGLE_SIZE: Field = Field::new(11, 10);
const SINGLE_OPCODE_STRUCTURE_BIT: u32 = 1;
const SINGLE_OPCODE_SHIFT: u32 = 1;
const SELECT_BYTE: u32 = 0;
const SELECT_HALF: u32 = 1;
const SELECT_WORD_DOUBLE: u32 = 2;
const WORD_SIZE_FIELD: u8 = 0;
const DOUBLE_SIZE_FIELD: u8 = 1;
const ODD_SIZE_BIT: u8 = 1;
const BYTE_Q_SHIFT: u32 = 3;
const BYTE_S_SHIFT: u32 = 2;
const HALF_Q_SHIFT: u32 = 2;
const HALF_S_SHIFT: u32 = 1;
const WORD_Q_SHIFT: u32 = 1;
const HALF_SIZE_FIELD_SHIFT: u32 = 1;
const SP_REGISTER: u8 = 31;
const ONE: u8 = 1;
const TWO: u8 = 2;
const THREE: u8 = 3;
const FOUR: u8 = 4;
const FULL_BYTES: u64 = 16;
const HALF_BYTES: u64 = 8;

pub fn pair(raw: u32) -> Option<V> {
    if raw & PAIR_MASK != PAIR_VALUE {
        return None;
    }
    let opc = PAIR_OPC.get(raw);
    if opc == PAIR_RESERVED_OPC {
        return None;
    }
    let mut v = regs3(raw, if LOAD.is_set(raw) { Kind::Ldpv } else { Kind::Stpv });
    v.m = low_byte(RT2.get(raw));
    v.x = field_u8(PAIR_INDEXING, raw);
    v.size = low_byte(PAIR_SIZE_BASE.wrapping_add(opc));
    v.imm = sign_extend(u64::from(PAIR_OFFSET.get(raw)), PAIR_OFFSET_BITS).wrapping_shl(u32::from(v.size));
    Some(v)
}

pub fn multiple(raw: u32) -> Option<V> {
    let post = POST_INDEX.is_set(raw);
    let reserved =
        if post { MULTIPLE_RESERVED_BIT.is_set(raw) } else { MULTIPLE_RESERVED_FIELD.get(raw) != 0 };
    if reserved {
        return None;
    }
    let registers = register_count(MULTIPLE_OPCODE.get(raw))?;
    let mut v = regs3(raw, if LOAD.is_set(raw) { Kind::Ld1 } else { Kind::St1 });
    v.sh = registers;
    if post {
        let bytes = if v.q { FULL_BYTES } else { HALF_BYTES };
        write_back(&mut v, u64::from(registers).wrapping_mul(bytes));
    }
    Some(v)
}

fn register_count(opcode: u32) -> Option<u8> {
    match opcode {
        ONE_REGISTER => Some(ONE),
        TWO_REGISTERS => Some(TWO),
        THREE_REGISTERS => Some(THREE),
        FOUR_REGISTERS => Some(FOUR),
        _ => None,
    }
}

fn write_back(v: &mut V, step: u64) {
    if v.m == SP_REGISTER {
        v.x = MEM_POST_IMMEDIATE;
        v.imm = step;
    } else {
        v.x = MEM_POST_REGISTER;
    }
}

pub fn decode(raw: u32) -> Option<V> {
    if SINGLE_STRUCTURE.is_set(raw) { single(raw) } else { multiple(raw) }
}

fn single(raw: u32) -> Option<V> {
    let post = POST_INDEX.is_set(raw);
    if !post && SINGLE_RESERVED_FIELD.get(raw) != 0 {
        return None;
    }
    let opcode = SINGLE_OPCODE.get(raw);
    if opcode & SINGLE_OPCODE_STRUCTURE_BIT != 0 || SINGLE_MULTI_STRUCTURE.is_set(raw) {
        return None;
    }
    let load = LOAD.is_set(raw);
    let mut v = regs3(raw, if load { Kind::Ld1s } else { Kind::St1s });
    v.idx[0] = lane_index(&mut v, raw, opcode.wrapping_shr(SINGLE_OPCODE_SHIFT), load)?;
    v.sh = 1;
    if post {
        let step = 1_u64.wrapping_shl(u32::from(v.size));
        write_back(&mut v, step);
    }
    Some(v)
}

fn lane_index(v: &mut V, raw: u32, select: u32, load: bool) -> Option<u8> {
    let q = flag(Q.is_set(raw));
    let s = flag(SINGLE_S.is_set(raw));
    let size = field_u8(SINGLE_SIZE, raw);
    match select {
        SELECT_BYTE => {
            v.size = SIZE_B;
            Some((q << BYTE_Q_SHIFT) | (s << BYTE_S_SHIFT) | size)
        }
        SELECT_HALF => {
            if size & ODD_SIZE_BIT != 0 {
                return None;
            }
            v.size = SIZE_H;
            Some((q << HALF_Q_SHIFT) | (s << HALF_S_SHIFT) | (size >> HALF_SIZE_FIELD_SHIFT))
        }
        SELECT_WORD_DOUBLE => {
            if size == WORD_SIZE_FIELD {
                v.size = SIZE_S;
                return Some((q << WORD_Q_SHIFT) | s);
            }
            if size != DOUBLE_SIZE_FIELD || s != 0 {
                return None;
            }
            v.size = SIZE_D;
            Some(q)
        }
        _ => {
            if !load || s != 0 {
                return None;
            }
            v.k = Kind::Ld1r;
            v.size = size;
            Some(0)
        }
    }
}
