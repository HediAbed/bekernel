use std::vec::Vec;

use kwemu_decode::{Kind, Op, SMP, decode};

use crate::dispatch::Generics;
use crate::kills::{Kills, entry_kills};

const PC: u64 = 0x1000;
const MOVZ_X1: u32 = 0xd280_0021;
const MOVZ_X2: u32 = 0xd280_0042;
const ADD_X3_X1: u32 = 0x9100_0823;
const ADD_X1_X1: u32 = 0x9100_0421;
const LDR_X0_X1: u32 = 0xf940_0020;
const CMP_X0: u32 = 0xf100_141f;
const CSEL_X6_X0_X1_LT: u32 = 0x9a81_b006;
const ADCS_X7_X8_X9: u32 = 0xba09_0107;
const LINK_REGISTER_BIT: u32 = 1 << 30;
const X1: u32 = 1 << 1;
const X2: u32 = 1 << 2;
const X3: u32 = 1 << 3;

fn ops(words: &[u32]) -> Vec<Op> {
    words.iter().map(|word| decode(*word, PC, SMP).op).collect()
}

fn kills_of(words: &[u32]) -> Kills {
    entry_kills(&Generics::NONE, &ops(words))
}

#[test]
fn a_register_written_before_any_read_is_killed() {
    assert_eq!(kills_of(&[MOVZ_X1, MOVZ_X2, ADD_X3_X1]).x, X1 | X2 | X3);
}

#[test]
fn a_register_read_before_it_is_written_is_not_killed() {
    assert_eq!(kills_of(&[ADD_X1_X1, MOVZ_X1]).x, 0);
    assert_eq!(kills_of(&[ADD_X3_X1, MOVZ_X1]).x, X3);
}

#[test]
fn the_prefix_ends_at_the_first_word_that_can_leave_the_module() {
    assert_eq!(kills_of(&[MOVZ_X1, LDR_X0_X1, MOVZ_X2]).x, X1);
    assert_eq!(kills_of(&[LDR_X0_X1, MOVZ_X1]), Kills::NONE);
}

#[test]
fn flags_written_before_any_read_are_killed_and_flags_read_first_are_not() {
    assert!(kills_of(&[CMP_X0]).flags);
    assert!(kills_of(&[MOVZ_X1, CMP_X0, CSEL_X6_X0_X1_LT]).flags);
    assert!(!kills_of(&[CSEL_X6_X0_X1_LT, CMP_X0]).flags);
    assert!(!kills_of(&[ADCS_X7_X8_X9]).flags);
    assert!(!kills_of(&[MOVZ_X1]).flags);
}

#[test]
fn a_folded_branch_keeps_the_prefix_going_and_a_folded_call_writes_the_link_register() {
    let folded = Op { imm: PC, ..Op::of(Kind::BF) };
    let call = Op { imm: PC, ..Op::of(Kind::BlF) };
    let movz = decode(MOVZ_X1, PC, SMP).op;
    let kills = entry_kills(&Generics::NONE, &[folded, call, movz]);
    assert_eq!(kills.x, LINK_REGISTER_BIT | X1);
}
