use kwemu_state::field::Field;

use super::fields::{CONDITION, IMMR, IMMS, OPC, RA, RD, RM, RN, Regs, SET_FLAGS, SF, SUBTRACT};
use crate::word::Word;

const SHIFT_AMOUNT: Field = Field::new(15, 10);
const SHIFT_KIND: Field = Field::new(23, 22);
const EXTEND_OPTION: Field = Field::new(15, 13);
const EXTEND_AMOUNT: Field = Field::new(12, 10);
const IMM12: Field = Field::new(21, 10);
const LSL12: Field = Field::new(22, 22);
const LOGICAL_N: Field = Field::new(22, 22);
const LOGICAL_INVERT: Field = Field::new(21, 21);
const WIDE_SHIFT: Field = Field::new(22, 21);
const WIDE_IMM: Field = Field::new(20, 5);
const BITFIELD_N: Field = Field::new(22, 22);
const PC_PAGE: Field = Field::new(31, 31);
const PC_LOW: Field = Field::new(30, 29);
const PC_HIGH_SHIFT: u32 = 2;
const PC_HIGH: Field = Field::new(23, 5);
const COMPARE_IMM_FLAG: Field = Field::new(11, 11);
const COMPARE_OP: Field = Field::new(30, 30);
const COMPARE_NZCV: Field = Field::new(3, 0);
const COMPARE_IMM5: Field = RM;
const SELECT_OP: Field = Field::new(30, 30);
const SELECT_O2: Field = Field::new(10, 10);
const VARIABLE_OP: Field = Field::new(11, 10);
const MULTIPLY_SUBTRACT: Field = Field::new(15, 15);
const LONG_UNSIGNED: Field = Field::new(23, 23);
const ONE_SOURCE_OP: Field = Field::new(15, 10);
const CRC_CASTAGNOLI: Field = Field::new(12, 12);
const CRC_SIZE: Field = Field::new(11, 10);
const DIVIDE_SIGNED: Field = Field::new(10, 10);

const ADD_SUB_IMM: u32 = 0x1100_0000;
const LOGICAL_IMM: u32 = 0x1200_0000;
const MOVE_WIDE: u32 = 0x1280_0000;
const PC_RELATIVE: u32 = 0x1000_0000;
const BITFIELD: u32 = 0x1300_0000;
const EXTRACT: u32 = 0x1380_0000;
const ADD_SUB_SHIFTED: u32 = 0x0b00_0000;
const ADD_SUB_EXTENDED: u32 = 0x0b20_0000;
const LOGICAL_SHIFTED: u32 = 0x0a00_0000;
const ADD_SUB_CARRY: u32 = 0x1a00_0000;
const CONDITIONAL_COMPARE: u32 = 0x3a40_0000;
const CONDITIONAL_SELECT: u32 = 0x1a80_0000;
const VARIABLE_SHIFT: u32 = 0x1ac0_2000;
const DIVIDE: u32 = 0x1ac0_0800;
const MULTIPLY_ADD: u32 = 0x1b00_0000;
const MULTIPLY_LONG: u32 = 0x9b20_0000;
const MULTIPLY_HIGH_SIGNED: u32 = 0x9b40_7c00;
const MULTIPLY_HIGH_UNSIGNED: u32 = 0x9bc0_7c00;
const ONE_SOURCE: u32 = 0x5ac0_0000;
const CRC32: u32 = 0x1ac0_4000;
const CRC_DOUBLE_SIZE: u32 = 3;
const COMPARE_REGISTER_FORM: u32 = 0;
const COMPARE_IMMEDIATE_FORM: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arith {
    pub wide: bool,
    pub subtract: bool,
    pub flags: bool,
}

fn sf(width64: bool) -> u32 {
    u32::from(width64)
}

#[must_use]
pub fn add_sub_imm(arith: Arith, lsl12: bool, imm12: u32, r: Regs) -> u32 {
    Word::new(ADD_SUB_IMM)
        .with(SF, sf(arith.wide))
        .with(SUBTRACT, u32::from(arith.subtract))
        .with(SET_FLAGS, u32::from(arith.flags))
        .with(LSL12, u32::from(lsl12))
        .with(IMM12, imm12)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn logical_imm(width64: bool, opc: u32, bitmask: (u32, u32, u32), r: Regs) -> u32 {
    let (n_flag, rotate, size_bits) = bitmask;
    Word::new(LOGICAL_IMM)
        .with(SF, sf(width64))
        .with(OPC, opc)
        .with(LOGICAL_N, n_flag)
        .with(IMMR, rotate)
        .with(IMMS, size_bits)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn move_wide(width64: bool, opc: u32, halfword: u32, imm16: u32, rd: u32) -> u32 {
    Word::new(MOVE_WIDE)
        .with(SF, sf(width64))
        .with(OPC, opc)
        .with(WIDE_SHIFT, halfword)
        .with(WIDE_IMM, imm16)
        .with(RD, rd)
        .bits()
}

#[must_use]
pub fn pc_relative(page: bool, offset: i64, rd: u32) -> u32 {
    Word::new(PC_RELATIVE)
        .with(PC_PAGE, u32::from(page))
        .with_signed(PC_LOW, offset)
        .with_signed(PC_HIGH, offset >> PC_HIGH_SHIFT)
        .with(RD, rd)
        .bits()
}

#[must_use]
pub fn bitfield(width64: bool, opc: u32, fields: (u32, u32), r: Regs) -> u32 {
    let (rotate, last) = fields;
    Word::new(BITFIELD)
        .with(SF, sf(width64))
        .with(OPC, opc)
        .with(BITFIELD_N, sf(width64))
        .with(IMMR, rotate)
        .with(IMMS, last)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn extract(width64: bool, lsb: u32, r: Regs) -> u32 {
    Word::new(EXTRACT)
        .with(SF, sf(width64))
        .with(BITFIELD_N, sf(width64))
        .with(RM, r.rm)
        .with(IMMS, lsb)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn add_sub_shifted(arith: Arith, shift: (u32, u32), r: Regs) -> u32 {
    let (kind, amount) = shift;
    Word::new(ADD_SUB_SHIFTED)
        .with(SF, sf(arith.wide))
        .with(SUBTRACT, u32::from(arith.subtract))
        .with(SET_FLAGS, u32::from(arith.flags))
        .with(SHIFT_KIND, kind)
        .with(SHIFT_AMOUNT, amount)
        .with(RM, r.rm)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn add_sub_extended(arith: Arith, extend: (u32, u32), r: Regs) -> u32 {
    let (option, amount) = extend;
    Word::new(ADD_SUB_EXTENDED)
        .with(SF, sf(arith.wide))
        .with(SUBTRACT, u32::from(arith.subtract))
        .with(SET_FLAGS, u32::from(arith.flags))
        .with(EXTEND_OPTION, option)
        .with(EXTEND_AMOUNT, amount)
        .with(RM, r.rm)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn logical_shifted(width64: bool, opc: u32, invert: bool, shift: (u32, u32), r: Regs) -> u32 {
    let (kind, amount) = shift;
    Word::new(LOGICAL_SHIFTED)
        .with(SF, sf(width64))
        .with(OPC, opc)
        .with(SHIFT_KIND, kind)
        .with(LOGICAL_INVERT, u32::from(invert))
        .with(SHIFT_AMOUNT, amount)
        .with(RM, r.rm)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn add_sub_carry(arith: Arith, r: Regs) -> u32 {
    Word::new(ADD_SUB_CARRY)
        .with(SF, sf(arith.wide))
        .with(SUBTRACT, u32::from(arith.subtract))
        .with(SET_FLAGS, u32::from(arith.flags))
        .with(RM, r.rm)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn conditional_compare(
    width64: bool,
    subtract: bool,
    immediate: bool,
    operands: (u32, u32),
    r: (u32, u32),
) -> u32 {
    let (condition, nzcv) = operands;
    let (rn, source) = r;
    let form = if immediate { COMPARE_IMMEDIATE_FORM } else { COMPARE_REGISTER_FORM };
    Word::new(CONDITIONAL_COMPARE)
        .with(SF, sf(width64))
        .with(COMPARE_OP, u32::from(subtract))
        .with(COMPARE_IMM5, source)
        .with(CONDITION, condition)
        .with(COMPARE_IMM_FLAG, form)
        .with(RN, rn)
        .with(COMPARE_NZCV, nzcv)
        .bits()
}

#[must_use]
pub fn conditional_select(width64: bool, variant: (u32, u32), condition: u32, r: Regs) -> u32 {
    let (op, o2) = variant;
    Word::new(CONDITIONAL_SELECT)
        .with(SF, sf(width64))
        .with(SELECT_OP, op)
        .with(RM, r.rm)
        .with(CONDITION, condition)
        .with(SELECT_O2, o2)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn variable_shift(width64: bool, kind: u32, r: Regs) -> u32 {
    Word::new(VARIABLE_SHIFT)
        .with(SF, sf(width64))
        .with(VARIABLE_OP, kind)
        .with(RM, r.rm)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn divide(width64: bool, signed: bool, r: Regs) -> u32 {
    Word::new(DIVIDE)
        .with(SF, sf(width64))
        .with(DIVIDE_SIGNED, u32::from(signed))
        .with(RM, r.rm)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn multiply_add(width64: bool, subtract: bool, r: Regs, ra: u32) -> u32 {
    Word::new(MULTIPLY_ADD)
        .with(SF, sf(width64))
        .with(RM, r.rm)
        .with(MULTIPLY_SUBTRACT, u32::from(subtract))
        .with(RA, ra)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn multiply_long(unsigned: bool, subtract: bool, r: Regs, ra: u32) -> u32 {
    Word::new(MULTIPLY_LONG)
        .with(LONG_UNSIGNED, u32::from(unsigned))
        .with(RM, r.rm)
        .with(MULTIPLY_SUBTRACT, u32::from(subtract))
        .with(RA, ra)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn multiply_high(unsigned: bool, r: Regs) -> u32 {
    let base = if unsigned { MULTIPLY_HIGH_UNSIGNED } else { MULTIPLY_HIGH_SIGNED };
    Word::new(base).with(RM, r.rm).with(RN, r.rn).with(RD, r.rd).bits()
}

#[must_use]
pub fn one_source(width64: bool, opcode: u32, r: Regs) -> u32 {
    Word::new(ONE_SOURCE)
        .with(SF, sf(width64))
        .with(ONE_SOURCE_OP, opcode)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn crc32(castagnoli: bool, size: u32, r: Regs) -> u32 {
    let wide = size == CRC_DOUBLE_SIZE;
    Word::new(CRC32)
        .with(SF, sf(wide))
        .with(CRC_CASTAGNOLI, u32::from(castagnoli))
        .with(CRC_SIZE, size)
        .with(RM, r.rm)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}
