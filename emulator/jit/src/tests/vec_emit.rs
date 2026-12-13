use kwemu_decode::{Kind as OpKind, Op};
use kwemu_mmu::types::Block;
use kwemu_state::isa::{Feature, IMPLEMENTED, Isa};

use super::fresh;
use crate::dispatch::{Generics, emit_op, usage};
use crate::emit::Emit;
use crate::families::vec::NO_PEND;
use crate::usage::At;

const ADD_4S: u32 = 0x4ea2_8420;
const AESE_V3_V4: u32 = 0x4e28_4883;
const AESMC_V3_V3: u32 = 0x4e28_6863;
const AESMC_V5_V3: u32 = 0x4e28_6865;
const AESD_V3_V4: u32 = 0x4e28_5883;
const AESIMC_V3_V3: u32 = 0x4e28_7863;
const PENDING_REGISTER: u8 = 3;
const PC: u64 = 0x1000;

fn generics(isa: u64) -> Generics {
    Generics { simd: true, table_ok: true, address: 0, isa: Isa(isa) }
}

fn generic_op(word: u32) -> Op {
    let [d, e, f, g] = word.to_le_bytes();
    Op { d, e, f, g, imm: PC, ..Op::of(OpKind::Generic) }
}

fn run(isa: u64, words: &[u32]) -> (usize, u8) {
    let mut buffer = fresh();
    let mut e = Emit::new(&mut buffer, false);
    e.simd = true;
    e.table = true;
    e.generics = generics(isa);
    let block = Block::default();
    let at = At { k: 0, pc: PC, b: &block, word: 0, self_loop: false };
    for word in words {
        emit_op(&mut e, &generic_op(*word), &at);
    }
    (e.pos, e.x.vec.pend)
}

#[test]
fn an_aese_stays_pending_until_the_aesmc_of_the_same_register_consumes_it() {
    let (_, pending) = run(IMPLEMENTED, &[AESE_V3_V4]);
    assert_eq!(pending, PENDING_REGISTER);
    let (_, fused) = run(IMPLEMENTED, &[AESE_V3_V4, AESMC_V3_V3]);
    assert_eq!(fused, NO_PEND);
}

#[test]
fn any_other_op_flushes_the_pending_state_before_it_is_emitted() {
    let (fused_length, _) = run(IMPLEMENTED, &[AESE_V3_V4, AESMC_V3_V3]);
    let (flushed_length, pending) = run(IMPLEMENTED, &[AESE_V3_V4, ADD_4S]);
    assert_eq!(pending, NO_PEND);
    let (alone, _) = run(IMPLEMENTED, &[ADD_4S]);
    assert!(flushed_length > alone);
    assert_ne!(flushed_length, fused_length);
}

#[test]
fn a_mix_of_another_register_or_direction_does_not_fuse() {
    let (_, other_register) = run(IMPLEMENTED, &[AESE_V3_V4, AESMC_V5_V3]);
    assert_eq!(other_register, NO_PEND);
    let (fused, _) = run(IMPLEMENTED, &[AESE_V3_V4, AESMC_V3_V3]);
    let (wrong_direction, _) = run(IMPLEMENTED, &[AESE_V3_V4, AESIMC_V3_V3]);
    let (inverse_pair, _) = run(IMPLEMENTED, &[AESD_V3_V4, AESIMC_V3_V3]);
    assert_ne!(wrong_direction, fused);
    assert_ne!(inverse_pair, wrong_direction);
}

#[test]
fn a_feature_that_is_off_is_not_emitted_inline() {
    let (with_aes, _) = run(IMPLEMENTED, &[AESE_V3_V4]);
    let (without_aes, pending) = run(IMPLEMENTED & !Feature::Aes.bit(), &[AESE_V3_V4]);
    assert_eq!(pending, NO_PEND);
    assert_ne!(with_aes, without_aes);
}

#[test]
fn a_vector_word_reads_and_writes_its_registers_for_the_prologue() {
    let used = usage(&generics(IMPLEMENTED), &generic_op(ADD_4S));
    assert!(used.vread != 0 && used.vwrite == 1);
}
