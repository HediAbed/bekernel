use kwemu_exec::families::branch::registers::DCZID;
use kwemu_exec::families::fp::arith::expand_immediate;
use kwemu_exec::families::simd::movement::expand_modified_immediate;
use kwemu_exec::shared::fpu::{DOUBLE, SINGLE};
use kwemu_state::field::{BYTE_BITS, Bit, Field, LOW_WORD_MASK, RA, RD, RM, RN, low_byte, ones};
use kwemu_state::operand::replicate;

use super::{Fast, Kind};
use crate::flags::CONDITION_MASKS;

const FMOV_MASK: u32 = 0xffff_fc00;
const FMOV_W_FROM_S: u32 = 0x1e26_0000;
const FMOV_X_FROM_D: u32 = 0x9e66_0000;
const FMOV_X_FROM_HIGH: u32 = 0x9eae_0000;
const FMOV_S_FROM_W: u32 = 0x1e27_0000;
const FMOV_D_FROM_X: u32 = 0x9e67_0000;
const FMOV_HIGH_FROM_X: u32 = 0x9eaf_0000;
const MRS_MASK: u32 = 0xffff_ffe0;
const MRS_FPCR: u32 = 0xd53b_4400;
const MRS_FPSR: u32 = 0xd53b_4420;
const MRS_NZCV: u32 = 0xd53b_4200;
const MRS_DCZID: u32 = 0xd53b_00e0;
const FPSR_SELECT: u8 = 1;
const MODIFIED_MASK: u32 = 0x9ff8_0c00;
const MODIFIED_VALUE: u32 = 0x0f00_0400;
const LOGIC_MASK: u32 = 0x9f20_fc00;
const LOGIC_VALUE: u32 = 0x0e20_1c00;
const COPY_MASK: u32 = 0xbfe0_8400;
const COPY_VALUE: u32 = 0x0e00_0400;
const FCMP_MASK: u32 = 0xffa0_fc07;
const FCMP_VALUE: u32 = 0x1e20_2000;
const FCMP_ZERO: u32 = 8;
const THREE_SOURCE_MASK: u32 = 0xff80_0000;
const THREE_SOURCE_VALUE: u32 = 0x1f00_0000;
const SCALAR_MASK: u32 = 0x7fa0_0000;
const SCALAR_VALUE: u32 = 0x1e20_0000;
const IMMEDIATE_MARK: u32 = 0b100;
const COMPARE_MARK: u32 = 0b1000;
const ONE_SOURCE_MARK: u32 = 0b10000;
const TWO_SOURCE_MARK: u32 = 0b10;
const SELECT_MARK: u32 = 0b11;
const ONE_SOURCE_FCVT_TO_DOUBLE: u32 = 0b00_0101;
const ONE_SOURCE_FCVT_TO_SINGLE: u32 = 0b00_0100;
const ONE_SOURCE_SQRT: u32 = 3;
const ONE_SOURCE_LAST_MOVE: u32 = 2;
const CONVERT_SCVTF: u32 = 0b00_010;
const CONVERT_UCVTF: u32 = 0b00_011;
const CONVERT_FCVTZS: u32 = 0b11_000;
const CONVERT_FCVTZU: u32 = 0b11_001;
const TWO_SOURCE_LAST_ARITH: u32 = 3;
const TWO_SOURCE_LAST_MINMAX: u32 = 7;
const MINMAX_BASE: u32 = 4;
const COPY_DUP: u32 = 0b0001;
const COPY_INS: u32 = 0b0011;
const COPY_UMOV: u32 = 0b0111;
const ELEMENT_MASK: u32 = 15;
const DOUBLE_SIZE: u32 = 3;
const LOGIC_LAST_OP: u32 = 4;
const OP_BIT_SHIFT: u32 = 2;
const INVERTING_LIMIT: u32 = 14;
const SHIFTED_IMMEDIATE_LIMIT: u32 = 12;
const CMODE_ODD: u32 = 1;
const HALF_BITS: u32 = 6;
const HALF_MASK: u32 = (1 << HALF_BITS) - 1;
const ALL_ONES: u64 = u64::MAX;

const QBIT: Bit = Bit::new(30);
const OPBIT: Bit = Bit::new(29);
const SF: Bit = Bit::new(31);
const FTYPE_LOW: Bit = Bit::new(22);
const CMODE: Field = Field::new(15, 12);
const IMM8_HIGH: Field = Field::new(18, 16);
const IMM8_LOW: Field = Field::new(9, 5);
const IMM8_LOW_BITS: u32 = 5;
const LOGIC_SIZE: Field = Field::new(23, 22);
const IMM5: Field = Field::new(20, 16);
const IMM4: Field = Field::new(14, 11);
const FP_OPCODE: Field = Field::new(15, 10);
const FP_CONVERT_SELECT: Field = Field::new(20, 16);
const FP_ONE_SOURCE_MARK: Field = Field::new(14, 10);
const FP_ONE_SOURCE_OPCODE: Field = Field::new(20, 15);
const FP_IMMEDIATE_MARK: Field = Field::new(12, 10);
const FP_IMMEDIATE_RESERVED: Field = Field::new(9, 5);
const FP_IMMEDIATE_VALUE: Field = Field::new(20, 13);
const FP_COMPARE_MARK: Field = Field::new(13, 10);
const FP_FORM: Field = Field::new(11, 10);
const FP_OPC: Field = Field::new(15, 12);
const FP_CONDITION: Field = Field::new(15, 12);
const FP_NEGATE: Bit = Bit::new(21);
const FP_SUBTRACT: Bit = Bit::new(15);
const FP_CONVERT_UNSIGNED: Bit = Bit::new(16);

#[must_use]
pub fn decode(word: u32) -> Option<Fast> {
    let d = low_byte(RD.get(word));
    let n = low_byte(RN.get(word));
    let m = low_byte(RM.get(word));
    if let Some(fast) = general_move(word, d, n) {
        return Some(fast);
    }
    if let Some(fast) = system_register(word, d) {
        return Some(fast);
    }
    if word & MODIFIED_MASK == MODIFIED_VALUE {
        return modified_immediate(word, d);
    }
    if word & LOGIC_MASK == LOGIC_VALUE {
        return vector_logic(word, (d, n, m));
    }
    if word & COPY_MASK == COPY_VALUE {
        return vector_copy(word, d, n);
    }
    if word & FCMP_MASK == FCMP_VALUE {
        return Some(Fast {
            n,
            m,
            h: low_byte(FTYPE_LOW.value(word)),
            zero: word & FCMP_ZERO != 0,
            ..Fast::of(Kind::Fcmp)
        });
    }
    scalar_fp(word, (d, n, m))
}

fn general_move(word: u32, d: u8, n: u8) -> Option<Fast> {
    let base = Fast { d, n, ..Fast::of(Kind::ToX) };
    match word & FMOV_MASK {
        FMOV_W_FROM_S => Some(Fast { mask: LOW_WORD_MASK, ..base }),
        FMOV_X_FROM_D => Some(Fast { mask: ALL_ONES, ..base }),
        FMOV_X_FROM_HIGH => Some(Fast { h: 1, mask: ALL_ONES, ..base }),
        FMOV_S_FROM_W => Some(Fast { kind: Kind::FromX, mask: LOW_WORD_MASK, ..base }),
        FMOV_D_FROM_X => Some(Fast { kind: Kind::FromX, mask: ALL_ONES, ..base }),
        FMOV_HIGH_FROM_X => Some(Fast { kind: Kind::Ins64, h: 1, ..base }),
        _ => None,
    }
}

fn system_register(word: u32, d: u8) -> Option<Fast> {
    let base = Fast { d, ..Fast::of(Kind::MrsFp) };
    match word & MRS_MASK {
        MRS_FPCR => Some(base),
        MRS_FPSR => Some(Fast { h: FPSR_SELECT, ..base }),
        MRS_NZCV => Some(Fast { kind: Kind::MrsNzcv, ..base }),
        MRS_DCZID => Some(Fast { kind: Kind::MrsK, k: DCZID, ..base }),
        _ => None,
    }
}

fn modified_immediate(word: u32, d: u8) -> Option<Fast> {
    let q = QBIT.is_set(word);
    let op = OPBIT.is_set(word);
    let cmode = CMODE.get(word);
    if cmode & CMODE_ODD == 1 && cmode < SHIFTED_IMMEDIATE_LIMIT {
        return None;
    }
    let imm8 = (IMM8_HIGH.get(word) << IMM8_LOW_BITS) | IMM8_LOW.get(word);
    let imm = expand_modified_immediate(op, cmode, imm8, q)?;
    let k = if op && cmode < INVERTING_LIMIT { !imm } else { imm };
    Some(Fast { d, q, k, ..Fast::of(Kind::Movi) })
}

fn vector_logic(word: u32, (d, n, m): (u8, u8, u8)) -> Option<Fast> {
    let op = (OPBIT.value(word) << OP_BIT_SHIFT) | LOGIC_SIZE.get(word);
    if op > LOGIC_LAST_OP {
        return None;
    }
    Some(Fast { d, n, m, q: QBIT.is_set(word), op: low_byte(op), ..Fast::of(Kind::Logic) })
}

fn vector_copy(word: u32, d: u8, n: u8) -> Option<Fast> {
    let q = QBIT.is_set(word);
    let imm5 = IMM5.get(word);
    if imm5 & ELEMENT_MASK == 0 {
        return None;
    }
    let size = imm5.trailing_zeros();
    let esize = BYTE_BITS << size;
    let bit = (imm5 >> (size + 1)) * esize;
    let half = low_byte(bit >> HALF_BITS);
    match IMM4.get(word) {
        COPY_DUP if size == DOUBLE_SIZE && !q => None,
        COPY_DUP => Some(Fast { d, n, q, mask: ones(esize), k: replicate(1, esize), ..Fast::of(Kind::Dup) }),
        COPY_INS if !q || size != DOUBLE_SIZE => None,
        COPY_INS => Some(Fast { d, n, h: half, ..Fast::of(Kind::Ins64) }),
        COPY_UMOV if q != (size == DOUBLE_SIZE) => None,
        COPY_UMOV => Some(Fast {
            d,
            n,
            h: half,
            shift: low_byte(bit & HALF_MASK),
            mask: ones(esize),
            ..Fast::of(Kind::ToX)
        }),
        _ => None,
    }
}

fn scalar_fp(word: u32, (d, n, m): (u8, u8, u8)) -> Option<Fast> {
    let h = low_byte(FTYPE_LOW.value(word));
    let base = Fast { d, h, raw: word, ..Fast::of(Kind::Farith) };
    if word & THREE_SOURCE_MASK == THREE_SOURCE_VALUE {
        let op = (FP_NEGATE.value(word) << 1) | FP_SUBTRACT.value(word);
        return Some(Fast { kind: Kind::Fmadd, n, m, a: low_byte(RA.get(word)), op: low_byte(op), ..base });
    }
    if word & SCALAR_MASK != SCALAR_VALUE {
        return None;
    }
    let wide = SF.is_set(word);
    if FP_OPCODE.get(word) == 0 {
        return conversion(word, n, wide, base);
    }
    if wide {
        return None;
    }
    if FP_ONE_SOURCE_MARK.get(word) == ONE_SOURCE_MARK {
        return one_source(word, Fast { n, ..base });
    }
    if FP_IMMEDIATE_MARK.get(word) == IMMEDIATE_MARK {
        return immediate(word, base);
    }
    if FP_COMPARE_MARK.get(word) == COMPARE_MARK {
        return None;
    }
    match FP_FORM.get(word) {
        TWO_SOURCE_MARK => two_source(word, Fast { n, m, ..base }),
        SELECT_MARK => Some(Fast { kind: Kind::Fcsel, n, m, k: condition_mask(word), ..base }),
        _ => None,
    }
}

fn condition_mask(word: u32) -> u64 {
    let index = usize::try_from(FP_CONDITION.get(word)).unwrap_or_default();
    u64::from(CONDITION_MASKS.get(index).copied().unwrap_or_default())
}

fn conversion(word: u32, n: u8, wide: bool, base: Fast) -> Option<Fast> {
    let kind = match FP_CONVERT_SELECT.get(word) {
        CONVERT_SCVTF | CONVERT_UCVTF => Kind::Cvtf,
        CONVERT_FCVTZS | CONVERT_FCVTZU => Kind::Cvtz,
        _ => return None,
    };
    Some(Fast { kind, n, q: wide, op: low_byte(FP_CONVERT_UNSIGNED.value(word)), ..base })
}

fn one_source(word: u32, base: Fast) -> Option<Fast> {
    let opcode = FP_ONE_SOURCE_OPCODE.get(word);
    match opcode {
        0..=ONE_SOURCE_LAST_MOVE => Some(Fast { kind: Kind::Fmov1, op: low_byte(opcode), ..base }),
        ONE_SOURCE_SQRT => Some(Fast { kind: Kind::Fsqrt, ..base }),
        ONE_SOURCE_FCVT_TO_DOUBLE if base.h == 0 => Some(Fast { kind: Kind::Fcvt, ..base }),
        ONE_SOURCE_FCVT_TO_SINGLE if base.h == 1 => Some(Fast { kind: Kind::Fcvt, ..base }),
        _ => None,
    }
}

fn immediate(word: u32, base: Fast) -> Option<Fast> {
    if FP_IMMEDIATE_RESERVED.get(word) != 0 {
        return None;
    }
    let imm8 = FP_IMMEDIATE_VALUE.get(word);
    let k = if base.h == 1 { expand_immediate(DOUBLE, imm8) } else { expand_immediate(SINGLE, imm8) };
    Some(Fast { kind: Kind::Fimm, k, ..base })
}

fn two_source(word: u32, base: Fast) -> Option<Fast> {
    let opc = FP_OPC.get(word);
    if opc <= TWO_SOURCE_LAST_ARITH {
        return Some(Fast { op: low_byte(opc), ..base });
    }
    if opc <= TWO_SOURCE_LAST_MINMAX {
        return Some(Fast { kind: Kind::Fminmax, op: low_byte(opc - MINMAX_BASE), ..base });
    }
    None
}
