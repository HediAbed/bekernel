use kwemu_state::field::Field;

use super::fields::{RN, RS, RT, RT2, Regs, SIZE, VECTOR_FLAG};
use crate::word::Word;

const ACCESS_OPC: Field = Field::new(23, 22);
const PAIR_OPC: Field = SIZE;
const UNSIGNED_OFFSET: Field = Field::new(21, 10);
const SIGNED_OFFSET: Field = Field::new(20, 12);
const INDEX_MODE: Field = Field::new(11, 10);
const OFFSET_REGISTER_FLAG: Field = Field::new(21, 21);
const REGISTER_EXTEND: Field = Field::new(15, 13);
const REGISTER_SCALE: Field = Field::new(12, 12);
const PAIR_KIND: Field = Field::new(25, 23);
const PAIR_LOAD: Field = Field::new(22, 22);
const PAIR_OFFSET: Field = Field::new(21, 15);
const LITERAL_OFFSET: Field = Field::new(23, 5);
const EXCLUSIVE_O2: Field = Field::new(23, 23);
const EXCLUSIVE_LOAD: Field = Field::new(22, 22);
const EXCLUSIVE_O1: Field = Field::new(21, 21);
const EXCLUSIVE_O0: Field = Field::new(15, 15);
const ATOMIC_ACQUIRE: Field = Field::new(23, 23);
const ATOMIC_RELEASE: Field = Field::new(22, 22);
const ATOMIC_O3: Field = Field::new(15, 15);
const ATOMIC_OPERATION: Field = Field::new(14, 12);
const STRUCTURE_Q: Field = Field::new(30, 30);
const STRUCTURE_POST: Field = Field::new(23, 23);
const STRUCTURE_LOAD: Field = Field::new(22, 22);
const STRUCTURE_OPCODE: Field = Field::new(15, 12);
const STRUCTURE_SIZE: Field = Field::new(11, 10);
const STRUCTURE_RM: Field = Field::new(20, 16);

const LOAD_STORE_UNSIGNED: u32 = 0x3900_0000;
const LOAD_STORE_INDEXED: u32 = 0x3800_0000;
const LOAD_STORE_REGISTER: u32 = 0x3820_0800;
const LOAD_STORE_PAIR: u32 = 0x2800_0000;
const LOAD_LITERAL: u32 = 0x1800_0000;
const EXCLUSIVE: u32 = 0x0800_0000;
const ATOMIC_MEMORY: u32 = 0x3820_0000;
const STRUCTURE_MULTIPLE: u32 = 0x0c00_0000;

pub const MODE_UNSCALED: u32 = 0;
pub const MODE_POST: u32 = 1;
pub const MODE_PRE: u32 = 3;
pub const PAIR_POST: u32 = 1;
pub const PAIR_OFFSET_KIND: u32 = 2;
pub const PAIR_PRE: u32 = 3;
pub const NO_POST_REGISTER: u32 = 31;

#[must_use]
pub fn load_store_unsigned(size: u32, vector: bool, opc: u32, offset: u32, base: (u32, u32)) -> u32 {
    let (rn, rt) = base;
    Word::new(LOAD_STORE_UNSIGNED)
        .with(SIZE, size)
        .with(VECTOR_FLAG, u32::from(vector))
        .with(ACCESS_OPC, opc)
        .with(UNSIGNED_OFFSET, offset)
        .with(RN, rn)
        .with(RT, rt)
        .bits()
}

#[must_use]
pub fn load_store_indexed(size: u32, vector: bool, opc: u32, mode: (u32, i64), base: (u32, u32)) -> u32 {
    let (kind, offset) = mode;
    let (rn, rt) = base;
    Word::new(LOAD_STORE_INDEXED)
        .with(SIZE, size)
        .with(VECTOR_FLAG, u32::from(vector))
        .with(ACCESS_OPC, opc)
        .with_signed(SIGNED_OFFSET, offset)
        .with(INDEX_MODE, kind)
        .with(RN, rn)
        .with(RT, rt)
        .bits()
}

#[must_use]
pub fn load_store_register(size: u32, vector: bool, opc: u32, extend: (u32, bool), r: Regs) -> u32 {
    let (option, scaled) = extend;
    Word::new(LOAD_STORE_REGISTER)
        .with(SIZE, size)
        .with(VECTOR_FLAG, u32::from(vector))
        .with(ACCESS_OPC, opc)
        .with(OFFSET_REGISTER_FLAG, 1)
        .with(RS, r.rm)
        .with(REGISTER_EXTEND, option)
        .with(REGISTER_SCALE, u32::from(scaled))
        .with(RN, r.rn)
        .with(RT, r.rd)
        .bits()
}

#[must_use]
pub fn load_store_pair(
    opc: u32,
    vector: bool,
    kind: u32,
    load: bool,
    offset: i64,
    regs: (u32, u32, u32),
) -> u32 {
    let (rt, rt2, rn) = regs;
    Word::new(LOAD_STORE_PAIR)
        .with(PAIR_OPC, opc)
        .with(VECTOR_FLAG, u32::from(vector))
        .with(PAIR_KIND, kind)
        .with(PAIR_LOAD, u32::from(load))
        .with_signed(PAIR_OFFSET, offset)
        .with(RT2, rt2)
        .with(RN, rn)
        .with(RT, rt)
        .bits()
}

#[must_use]
pub fn load_literal(opc: u32, vector: bool, words: i64, rt: u32) -> u32 {
    Word::new(LOAD_LITERAL)
        .with(PAIR_OPC, opc)
        .with(VECTOR_FLAG, u32::from(vector))
        .with_signed(LITERAL_OFFSET, words)
        .with(RT, rt)
        .bits()
}

#[must_use]
pub fn exclusive(size: u32, flags: (bool, bool, bool, bool), r: (u32, u32, u32, u32)) -> u32 {
    let (ordered, load, pair, release_or_acquire) = flags;
    let (rs, rt2, rn, rt) = r;
    Word::new(EXCLUSIVE)
        .with(SIZE, size)
        .with(EXCLUSIVE_O2, u32::from(ordered))
        .with(EXCLUSIVE_LOAD, u32::from(load))
        .with(EXCLUSIVE_O1, u32::from(pair))
        .with(RS, rs)
        .with(EXCLUSIVE_O0, u32::from(release_or_acquire))
        .with(RT2, rt2)
        .with(RN, rn)
        .with(RT, rt)
        .bits()
}

#[must_use]
pub fn atomic_memory(size: u32, order: (bool, bool), operation: (u32, u32), regs: (u32, u32, u32)) -> u32 {
    let (acquire, release) = order;
    let (o3, opcode) = operation;
    let (rs, rn, rt) = regs;
    Word::new(ATOMIC_MEMORY)
        .with(SIZE, size)
        .with(ATOMIC_ACQUIRE, u32::from(acquire))
        .with(ATOMIC_RELEASE, u32::from(release))
        .with(RS, rs)
        .with(ATOMIC_O3, o3)
        .with(ATOMIC_OPERATION, opcode)
        .with(RN, rn)
        .with(RT, rt)
        .bits()
}

#[must_use]
pub fn structure_multiple(quad: bool, load: bool, shape: (u32, u32), post: Option<u32>, r: Regs) -> u32 {
    let (opcode, size) = shape;
    let word = Word::new(STRUCTURE_MULTIPLE)
        .with(STRUCTURE_Q, u32::from(quad))
        .with(STRUCTURE_LOAD, u32::from(load))
        .with(STRUCTURE_OPCODE, opcode)
        .with(STRUCTURE_SIZE, size)
        .with(RN, r.rn)
        .with(RT, r.rd);
    match post {
        Some(rm) => word.with(STRUCTURE_POST, 1).with(STRUCTURE_RM, rm).bits(),
        None => word.bits(),
    }
}
