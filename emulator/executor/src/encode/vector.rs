use kwemu_state::field::Field;

use super::fields::{CONDITION, RA, RD, RM, RN, Regs, SF};
use crate::word::Word;

const FP_TYPE: Field = Field::new(23, 22);
const FP_OPCODE2: Field = Field::new(15, 12);
const FP_OPCODE1: Field = Field::new(20, 15);
const FP_COMPARE_BITS: Field = Field::new(4, 3);
const FP_IMMEDIATE: Field = Field::new(20, 13);
const FP_CONVERT_MODE: Field = Field::new(20, 19);
const FP_CONVERT_OPCODE: Field = Field::new(18, 16);
const FP_FUSED_O1: Field = Field::new(21, 21);
const FP_FUSED_O0: Field = Field::new(15, 15);
const FP_CONDITIONAL_COMPARE_OP: Field = Field::new(4, 4);
const FP_CONDITIONAL_COMPARE_NZCV: Field = Field::new(3, 0);
const VECTOR_Q: Field = Field::new(30, 30);
const VECTOR_U: Field = Field::new(29, 29);
const VECTOR_SIZE: Field = Field::new(23, 22);
const THREE_SAME_OPCODE: Field = Field::new(15, 11);
const TWO_REGISTER_OPCODE: Field = Field::new(16, 12);
const ACROSS_OPCODE: Field = Field::new(16, 12);
const COPY_IMM5: Field = Field::new(20, 16);
const IMMEDIATE_OP: Field = Field::new(29, 29);
const IMMEDIATE_CMODE: Field = Field::new(15, 12);
const IMMEDIATE_HIGH: Field = Field::new(18, 16);
const IMMEDIATE_LOW: Field = Field::new(9, 5);
const PERMUTE_OPCODE: Field = Field::new(14, 12);
const SHIFT_IMMEDIATE: Field = Field::new(22, 16);
const SHIFT_OPCODE: Field = Field::new(15, 11);
const CRYPTO_OPCODE: Field = Field::new(15, 12);
const XAR_IMMEDIATE: Field = Field::new(15, 10);
const IMM8_HIGH_SHIFT: u32 = 5;
const IMM8_LOW_MASK: u32 = (1 << IMM8_HIGH_SHIFT) - 1;

const FP_TWO_SOURCE: u32 = 0x1e20_0800;
const FP_ONE_SOURCE: u32 = 0x1e20_4000;
const FP_COMPARE: u32 = 0x1e20_2000;
const FP_CONDITIONAL_SELECT: u32 = 0x1e20_0c00;
const FP_CONDITIONAL_COMPARE: u32 = 0x1e20_0400;
const FP_MOVE_IMMEDIATE: u32 = 0x1e20_1000;
const FP_INTEGER_CONVERT: u32 = 0x1e20_0000;
const FP_FUSED: u32 = 0x1f00_0000;
const SIMD_THREE_SAME: u32 = 0x0e20_0400;
const SIMD_TWO_REGISTER: u32 = 0x0e20_0800;
const SIMD_ACROSS: u32 = 0x0e30_0800;
const SIMD_DUP_GENERAL: u32 = 0x0e00_0c00;
const SIMD_UMOV: u32 = 0x0e00_3c00;
const SIMD_INS_GENERAL: u32 = 0x4e00_1c00;
const SIMD_MODIFIED_IMMEDIATE: u32 = 0x0f00_0400;
const SIMD_PERMUTE: u32 = 0x0e00_0800;
const SIMD_SHIFT: u32 = 0x0f00_0400;
const CRYPTO_AES: u32 = 0x4e28_0800;
const SHA3_THREE: u32 = 0xce00_0000;
const SHA3_XAR: u32 = 0xce80_0000;
const SHA3_RAX1: u32 = 0xce60_8c00;
const SHA3_BCAX_BIT: u32 = 0x0020_0000;

#[must_use]
pub fn fp_two_source(fp_type: u32, opcode: u32, r: Regs) -> u32 {
    Word::new(FP_TWO_SOURCE)
        .with(FP_TYPE, fp_type)
        .with(RM, r.rm)
        .with(FP_OPCODE2, opcode)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn fp_one_source(fp_type: u32, opcode: u32, r: Regs) -> u32 {
    Word::new(FP_ONE_SOURCE)
        .with(FP_TYPE, fp_type)
        .with(FP_OPCODE1, opcode)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn fp_compare(fp_type: u32, bits: u32, r: Regs) -> u32 {
    Word::new(FP_COMPARE)
        .with(FP_TYPE, fp_type)
        .with(RM, r.rm)
        .with(RN, r.rn)
        .with(FP_COMPARE_BITS, bits)
        .bits()
}

#[must_use]
pub fn fp_conditional_select(fp_type: u32, condition: u32, r: Regs) -> u32 {
    Word::new(FP_CONDITIONAL_SELECT)
        .with(FP_TYPE, fp_type)
        .with(RM, r.rm)
        .with(CONDITION, condition)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn fp_conditional_compare(fp_type: u32, operands: (u32, u32, bool), rn: u32, rm: u32) -> u32 {
    let (condition, nzcv, signaling) = operands;
    Word::new(FP_CONDITIONAL_COMPARE)
        .with(FP_TYPE, fp_type)
        .with(RM, rm)
        .with(CONDITION, condition)
        .with(RN, rn)
        .with(FP_CONDITIONAL_COMPARE_OP, u32::from(signaling))
        .with(FP_CONDITIONAL_COMPARE_NZCV, nzcv)
        .bits()
}

#[must_use]
pub fn fp_immediate(fp_type: u32, immediate: u32, rd: u32) -> u32 {
    Word::new(FP_MOVE_IMMEDIATE).with(FP_TYPE, fp_type).with(FP_IMMEDIATE, immediate).with(RD, rd).bits()
}

#[must_use]
pub fn fp_integer_convert(width64: bool, fp_type: u32, mode: (u32, u32), r: Regs) -> u32 {
    let (rmode, opcode) = mode;
    Word::new(FP_INTEGER_CONVERT)
        .with(SF, u32::from(width64))
        .with(FP_TYPE, fp_type)
        .with(FP_CONVERT_MODE, rmode)
        .with(FP_CONVERT_OPCODE, opcode)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn fp_fused(fp_type: u32, negate: (bool, bool), r: Regs, ra: u32) -> u32 {
    let (o1, o0) = negate;
    Word::new(FP_FUSED)
        .with(FP_TYPE, fp_type)
        .with(FP_FUSED_O1, u32::from(o1))
        .with(RM, r.rm)
        .with(FP_FUSED_O0, u32::from(o0))
        .with(RA, ra)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn simd_three_same(shape: (bool, bool, u32), opcode: u32, r: Regs) -> u32 {
    let (quad, unsigned, size) = shape;
    Word::new(SIMD_THREE_SAME)
        .with(VECTOR_Q, u32::from(quad))
        .with(VECTOR_U, u32::from(unsigned))
        .with(VECTOR_SIZE, size)
        .with(RM, r.rm)
        .with(THREE_SAME_OPCODE, opcode)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn simd_two_register(shape: (bool, bool, u32), opcode: u32, r: Regs) -> u32 {
    let (quad, unsigned, size) = shape;
    Word::new(SIMD_TWO_REGISTER)
        .with(VECTOR_Q, u32::from(quad))
        .with(VECTOR_U, u32::from(unsigned))
        .with(VECTOR_SIZE, size)
        .with(TWO_REGISTER_OPCODE, opcode)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn simd_across(shape: (bool, bool, u32), opcode: u32, r: Regs) -> u32 {
    let (quad, unsigned, size) = shape;
    Word::new(SIMD_ACROSS)
        .with(VECTOR_Q, u32::from(quad))
        .with(VECTOR_U, u32::from(unsigned))
        .with(VECTOR_SIZE, size)
        .with(ACROSS_OPCODE, opcode)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn simd_duplicate(quad: bool, imm5: u32, r: Regs) -> u32 {
    Word::new(SIMD_DUP_GENERAL)
        .with(VECTOR_Q, u32::from(quad))
        .with(COPY_IMM5, imm5)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn simd_move_to_general(quad: bool, imm5: u32, r: Regs) -> u32 {
    Word::new(SIMD_UMOV)
        .with(VECTOR_Q, u32::from(quad))
        .with(COPY_IMM5, imm5)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn simd_insert_general(imm5: u32, r: Regs) -> u32 {
    Word::new(SIMD_INS_GENERAL).with(COPY_IMM5, imm5).with(RN, r.rn).with(RD, r.rd).bits()
}

#[must_use]
pub fn simd_modified_immediate(quad: bool, op: u32, cmode: u32, imm8: u32, rd: u32) -> u32 {
    Word::new(SIMD_MODIFIED_IMMEDIATE)
        .with(VECTOR_Q, u32::from(quad))
        .with(IMMEDIATE_OP, op)
        .with(IMMEDIATE_HIGH, imm8 >> IMM8_HIGH_SHIFT)
        .with(IMMEDIATE_CMODE, cmode)
        .with(IMMEDIATE_LOW, imm8 & IMM8_LOW_MASK)
        .with(RD, rd)
        .bits()
}

#[must_use]
pub fn simd_permute(quad: bool, size: u32, opcode: u32, r: Regs) -> u32 {
    Word::new(SIMD_PERMUTE)
        .with(VECTOR_Q, u32::from(quad))
        .with(VECTOR_SIZE, size)
        .with(RM, r.rm)
        .with(PERMUTE_OPCODE, opcode)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn simd_shift_immediate(shape: (bool, bool), immediate: u32, opcode: u32, r: Regs) -> u32 {
    let (quad, unsigned) = shape;
    Word::new(SIMD_SHIFT)
        .with(VECTOR_Q, u32::from(quad))
        .with(VECTOR_U, u32::from(unsigned))
        .with(SHIFT_IMMEDIATE, immediate)
        .with(SHIFT_OPCODE, opcode)
        .with(RN, r.rn)
        .with(RD, r.rd)
        .bits()
}

#[must_use]
pub fn crypto_aes(opcode: u32, r: Regs) -> u32 {
    Word::new(CRYPTO_AES).with(CRYPTO_OPCODE, opcode).with(RN, r.rn).with(RD, r.rd).bits()
}

#[must_use]
pub fn sha3_three_register(clear: bool, r: Regs, ra: u32) -> u32 {
    let base = if clear { SHA3_THREE | SHA3_BCAX_BIT } else { SHA3_THREE };
    Word::new(base).with(RM, r.rm).with(RA, ra).with(RN, r.rn).with(RD, r.rd).bits()
}

#[must_use]
pub fn sha3_rotate_xor(rotate: u32, r: Regs) -> u32 {
    Word::new(SHA3_XAR).with(RM, r.rm).with(XAR_IMMEDIATE, rotate).with(RN, r.rn).with(RD, r.rd).bits()
}

#[must_use]
pub fn sha3_rax1(r: Regs) -> u32 {
    Word::new(SHA3_RAX1).with(RM, r.rm).with(RN, r.rn).with(RD, r.rd).bits()
}
