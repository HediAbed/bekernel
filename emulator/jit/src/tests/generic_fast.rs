use kwemu_state::isa::Isa;
use std::vec::Vec;

use kwemu_decode::{Kind as OpKind, Op};
use kwemu_mmu::types::Block;
use kwemu_state::frame::{FIRST_VECTOR_SLOT, NZCV_SLOT, ZR_SLOT};

use super::{fresh, with_emit};
use crate::dispatch::{Generics, emit_op, supported};
use crate::emit::Emit;
use crate::families::generic_fast::{Fast, Kind, decode, emit, usage as fast_usage};
use crate::offsets::{FPCR_OFF, FPSR_OFF};
use crate::slots;
use crate::usage::At;

const FMOV_X1_D2: u32 = 0x9e66_0041;
const FMOV_D3_X4: u32 = 0x9e67_0083;
const FMOV_S3_W4: u32 = 0x1e27_0083;
const FMOV_HIGH_X4: u32 = 0x9eaf_0083;
const MRS_DCZID_X5: u32 = 0xd53b_00e5;
const MRS_NZCV_X6: u32 = 0xd53b_4206;
const MRS_FPCR_X7: u32 = 0xd53b_4407;
const MRS_FPSR_X8: u32 = 0xd53b_4428;
const MOVI_Q_ZERO: u32 = 0x4f00_0400;
const ORR_V0_V1_V1: u32 = 0x4ea1_1c20;
const DUP_2D_X1: u32 = 0x4e08_0c20;
const DUP_2S_X1_64BIT_ELEMENT_BAD: u32 = 0x0e08_0c20;
const UMOV_X0_D1_1: u32 = 0x4e18_3c20;
const INS_D1_X2: u32 = 0x4e18_1c41;
const FCMP_D0_D1: u32 = 0x1e61_2000;
const FCMPE_D1_ZERO: u32 = 0x1e60_2028;
const FADD_D0_D1_D2: u32 = 0x1e62_2820;
const FCSEL_S0_S1_S2_EQ: u32 = 0x1e22_0c20;
const ORR_IMMEDIATE: u32 = 0x0f00_1400;
const NOT_FAST: u32 = 0xd503_201f;
const ALL_KINDS: [Kind; 20] = [
    Kind::ToX,
    Kind::FromX,
    Kind::Ins64,
    Kind::Movi,
    Kind::Logic,
    Kind::Dup,
    Kind::MrsFp,
    Kind::MrsNzcv,
    Kind::MrsK,
    Kind::Fcmp,
    Kind::Farith,
    Kind::Fsqrt,
    Kind::Fmov1,
    Kind::Fimm,
    Kind::Fcsel,
    Kind::Fminmax,
    Kind::Fmadd,
    Kind::Cvtf,
    Kind::Cvtz,
    Kind::Fcvt,
];
const DCZID_VALUE: u64 = 4;
const SLOT_BYTES: u64 = 8;
const WORD_BYTES: u64 = 4;

fn fast(word: u32) -> Fast {
    decode(word).unwrap()
}

fn emitted(word: u32, simd: bool) -> Vec<u8> {
    with_emit(false, |e| {
        e.simd = simd;
        let block = Block::default();
        let at = At { k: 0, pc: 0x1000, b: &block, word, self_loop: false };
        emit(e, &fast(word), &at);
    })
    .0
}

#[test]
fn general_moves_decode_with_their_masks_and_halves() {
    let to_x = fast(FMOV_X1_D2);
    assert_eq!((to_x.kind, to_x.d, to_x.n, to_x.mask, to_x.h), (Kind::ToX, 1, 2, u64::MAX, 0));
    let from_x = fast(FMOV_S3_W4);
    assert_eq!((from_x.kind, from_x.d, from_x.n, from_x.mask), (Kind::FromX, 3, 4, 0xffff_ffff));
    assert_eq!(fast(FMOV_D3_X4).mask, u64::MAX);
    let high = fast(FMOV_HIGH_X4);
    assert_eq!((high.kind, high.d, high.n, high.h), (Kind::Ins64, 3, 4, 1));
}

#[test]
fn system_register_reads_decode_to_their_kinds() {
    let dczid = fast(MRS_DCZID_X5);
    assert_eq!((dczid.kind, dczid.d, dczid.k), (Kind::MrsK, 5, DCZID_VALUE));
    assert_eq!(fast(MRS_NZCV_X6).kind, Kind::MrsNzcv);
    assert_eq!((fast(MRS_FPCR_X7).kind, fast(MRS_FPCR_X7).h), (Kind::MrsFp, 0));
    assert_eq!((fast(MRS_FPSR_X8).kind, fast(MRS_FPSR_X8).h), (Kind::MrsFp, 1));
}

#[test]
fn vector_forms_decode_and_the_reading_ones_are_left_to_the_interpreter() {
    let movi = fast(MOVI_Q_ZERO);
    assert_eq!((movi.kind, movi.q, movi.k), (Kind::Movi, true, 0));
    assert_eq!(decode(ORR_IMMEDIATE), None);
    let orr = fast(ORR_V0_V1_V1);
    assert_eq!((orr.kind, orr.op, orr.n, orr.m, orr.q), (Kind::Logic, 2, 1, 1, true));
    let dup = fast(DUP_2D_X1);
    assert_eq!((dup.kind, dup.mask, dup.k, dup.q), (Kind::Dup, u64::MAX, 1, true));
    assert_eq!(decode(DUP_2S_X1_64BIT_ELEMENT_BAD), None);
    let umov = fast(UMOV_X0_D1_1);
    assert_eq!((umov.kind, umov.h, umov.shift, umov.mask), (Kind::ToX, 1, 0, u64::MAX));
    let ins = fast(INS_D1_X2);
    assert_eq!((ins.kind, ins.d, ins.n, ins.h), (Kind::Ins64, 1, 2, 1));
}

#[test]
fn compares_and_selects_decode_their_operands() {
    let compare = fast(FCMP_D0_D1);
    assert_eq!((compare.kind, compare.h, compare.n, compare.m, compare.zero), (Kind::Fcmp, 1, 0, 1, false));
    assert!(fast(FCMPE_D1_ZERO).zero);
    let select = fast(FCSEL_S0_S1_S2_EQ);
    assert_eq!((select.kind, select.k), (Kind::Fcsel, 0xf0f0));
    assert_eq!(decode(NOT_FAST), None);
}

#[test]
fn arithmetic_words_decode_with_their_operation_and_raw_word() {
    let add = fast(FADD_D0_D1_D2);
    assert_eq!((add.kind, add.op, add.h, add.raw), (Kind::Farith, 2, 1, FADD_D0_D1_D2));
    assert_eq!(fast(FCMP_D0_D1).raw, 0);
}

#[test]
fn every_kind_writes_code() {
    for kind in ALL_KINDS {
        let block = Block::default();
        let at = At { k: 0, pc: 0, b: &block, word: 0, self_loop: false };
        let mut buffer = fresh();
        let mut e = Emit::new(&mut buffer, false);
        emit(&mut e, &Fast::of(kind), &at);
        assert!(e.pos > 0, "{kind:?}");
        assert!(e.ok, "{kind:?}");
        assert_eq!(e.nest, 0, "{kind:?}");
    }
}

#[test]
fn a_system_register_constant_is_loaded_into_its_general_register() {
    assert_eq!(emitted(MRS_DCZID_X5, false), [0x42, 0x04, 0x21, 0x2a]);
}

#[test]
fn fpcr_and_fpsr_sit_after_the_flags_in_the_register_file() {
    let flags = slots::off(NZCV_SLOT);
    assert_eq!(FPCR_OFF, flags + WORD_BYTES);
    assert_eq!(FPSR_OFF, FPCR_OFF + WORD_BYTES);
    assert_eq!(FPCR_OFF % SLOT_BYTES, WORD_BYTES);
}

#[test]
fn a_move_from_a_general_register_zeroes_the_high_half_in_both_forms() {
    let plain = emitted(FMOV_S3_W4, false);
    let wide = emitted(FMOV_S3_W4, true);
    assert_ne!(plain, wide);
    assert_eq!(
        plain.last().copied(),
        Some(slots::local(FIRST_VECTOR_SLOT + 7)).and_then(|local| u8::try_from(local).ok())
    );
}

#[test]
fn reading_flags_makes_the_usage_read_them_and_comparing_writes_them() {
    assert!(fast_usage(&fast(MRS_NZCV_X6)).flags_read);
    assert!(fast_usage(&fast(FCMP_D0_D1)).flags_write);
    assert!(fast_usage(&fast(FCSEL_S0_S1_S2_EQ)).flags_read);
    let zero = fast_usage(&fast(FCMPE_D1_ZERO));
    let register = fast_usage(&fast(FCMP_D0_D1));
    assert_eq!(zero.vread, 1 << 1);
    assert_eq!(register.vread, 1 | 1 << 1);
}

#[test]
fn the_zero_register_is_not_a_general_use() {
    let word = 0x9e66_0040 | 31;
    let usage = fast_usage(&fast(word));
    assert_eq!(usage.write, 0);
    assert_eq!(ZR_SLOT, kwemu_state::frame::ZR_SLOT);
}

fn generics() -> Generics {
    Generics { simd: true, table_ok: false, address: 0, isa: Isa(0) }
}

fn generic_op(word: u32) -> Op {
    let [d, e, f, g] = word.to_le_bytes();
    Op { d, e, f, g, imm: 0x1000, ..Op::of(OpKind::Generic) }
}

#[test]
fn the_dispatch_emits_every_decoded_fast_word() {
    let g = generics();
    assert!(supported(&g, &generic_op(FADD_D0_D1_D2)));
    let mut buffer = fresh();
    let mut e = Emit::new(&mut buffer, false);
    e.generics = g;
    let block = Block::default();
    let at = At { k: 0, pc: 0x1000, b: &block, word: 0, self_loop: false };
    assert_eq!(e.pos, 0);
    emit_op(&mut e, &generic_op(FADD_D0_D1_D2), &at);
    emit_op(&mut e, &generic_op(MRS_DCZID_X5), &at);
    assert!(e.pos > 0);
}
