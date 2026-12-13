use kwemu_decode::{Kind, Op, SMP, decode};
use kwemu_mmu::types::Block;

use super::block::CaseMember;
use crate::control::INSTRUCTION_BYTES;

use crate::flags::{ALWAYS_MASK, CONDITION_MASKS};

pub const FILLER_PC: u64 = 0x40_1000;
const FILLER_WORDS: [u32; 3] = [0x8b03_0041, 0xf940_0020, 0xf900_0020];
pub const ADD: usize = 0;
pub const LOAD: usize = 1;
pub const PAGE_BYTES: u64 = 4096;
pub const PAGE_MASK: u64 = PAGE_BYTES - 1;
pub const WORD_FORM: u8 = 32;

#[must_use]
pub fn bcond(mask: u16, imm: u64) -> Op {
    let [d, e] = mask.to_le_bytes();
    Op { d, e, imm, ..Op::of(Kind::Bcond) }
}

#[must_use]
pub fn condition(index: usize, imm: u64) -> Op {
    bcond(CONDITION_MASKS.get(index).copied().unwrap_or(ALWAYS_MASK), imm)
}

#[must_use]
pub const fn always(imm: u64) -> Op {
    let [d, e] = ALWAYS_MASK.to_le_bytes();
    Op { d, e, imm, ..Op::of(Kind::Bcond) }
}

#[must_use]
pub fn cbz(register: u8, word_form: bool, non_zero: bool, imm: u64) -> Op {
    let e = if word_form { WORD_FORM } else { 0 };
    Op { a: register, d: u8::from(non_zero), e, imm, ..Op::of(Kind::Cbz) }
}

#[must_use]
pub fn tbz(register: u8, bit: u8, non_zero: bool, imm: u64) -> Op {
    Op { a: register, d: bit, e: u8::from(non_zero), imm, ..Op::of(Kind::Tbz) }
}

#[must_use]
pub fn jump(kind: Kind, imm: u64) -> Op {
    Op { imm, ..Op::of(kind) }
}

#[must_use]
pub fn indirect(kind: Kind, register: u8) -> Op {
    Op { b: register, ..Op::of(kind) }
}

#[must_use]
pub fn followed(link: bool, target: u64, next: u64, start: u64) -> Op {
    let [d, e, ..] = next.wrapping_sub(start & !PAGE_MASK).to_le_bytes();
    if link { Op { d, e, imm: target, ..Op::of(Kind::BlF) } } else { Op { imm: target, ..Op::of(Kind::BF) } }
}

#[must_use]
pub const fn side_of(kind: Kind) -> Option<Kind> {
    match kind {
        Kind::Bcond => Some(Kind::BcondX),
        Kind::Cbz => Some(Kind::CbzX),
        Kind::Tbz => Some(Kind::TbzX),
        _ => None,
    }
}

#[must_use]
pub fn as_side_exit(op: &Op) -> Op {
    Op { kind: side_of(op.kind).unwrap_or(op.kind), ..*op }
}

#[must_use]
pub fn filler(index: usize) -> Op {
    let word = FILLER_WORDS.get(index).copied().unwrap_or_default();
    decode(word, FILLER_PC, SMP).op
}

#[must_use]
pub fn make_member(index: u32, pc: u64, ops: &[Op]) -> CaseMember {
    let goto = ops.last().is_some_and(|op| op.kind == Kind::Goto);
    let instructions = ops.len() - usize::from(goto);
    let end_pc = match ops.last() {
        Some(last) if goto => last.imm,
        _ => pc.wrapping_add(instructions as u64 * INSTRUCTION_BYTES),
    };
    let block = Block {
        pc,
        end_pc,
        ninsn: u16::try_from(instructions).unwrap_or(u16::MAX),
        op: u32::try_from(u64::from(index) * OP_STRIDE).unwrap_or_default(),
        tgen: 1,
        ..Block::default()
    };
    let mut member = CaseMember::new(index, block);
    for op in ops {
        member.push(*op);
    }
    member.seal();
    member
}

const OP_STRIDE: u64 = 128;
