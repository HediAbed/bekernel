use std::vec::Vec;

use kwemu_decode::{Decoded, Kind, Op};
use kwemu_exec::AtomicOperation;
use kwemu_state::frame::ZR_SLOT;
use kwemu_state::isa::{IMPLEMENTED, Isa};

use super::{fresh, with_emit};
use crate::dispatch::{GenericClass, Generics, emit_op, native_class, supported, usage};
use crate::emit::Emit;
use crate::families::atomic::{self, A, AtomicKind, Width};
use crate::locals::{L_VA, L_XBASE};
use crate::module::{CAP_AVAILABLE, CAP_TABLE, Form, ModuleError, emit_module};
use crate::region::Member;
use crate::slots::QWORD_ALIGNMENT;
use crate::test_support::block_ops::{ADD, filler, jump, make_member};
use crate::usage::{At, rd, wr};
use crate::wasm::{CALL, DROP, I64_AND, I64_STORE, LOCAL_SET, SELECT};
use kwemu_mmu::raw::RawWords;

const LDXR_X1_X2: u32 = 0xc85f_7c41;
const STXR_W3_X1_X2: u32 = 0xc803_7c41;
const LDAR_W1_X2: u32 = 0x88df_fc41;
const STLR_X1_X2: u32 = 0xc89f_fc41;
const CAS_X0_X1_X2: u32 = 0xc8a0_7c41;
const LDADD_X0_X1_X2: u32 = 0xf820_0041;
const SWP_X0_X1_X2: u32 = 0xf820_8041;
const LDUMIN_X0_X1_X2: u32 = 0xf820_7041;
const LDSMAXB_W0_W1_X2: u32 = 0x3820_4041;
const CLREX: u32 = 0xd503_3f5f;
const DMB_ISH: u32 = 0xd503_3bbf;
const DSB_SY: u32 = 0xd503_3f9f;
const ISB: u32 = 0xd503_3fdf;
const DC_ZVA_X3: u32 = 0xd50b_7423;
const NOT_ATOMIC: [u32; 8] =
    [0xc87f_0000, 0x88df_7c41, 0xc803_0c41, 0xc860_7c41, 0xc840_7c41, 0xfc20_0041, 0xf820_9041, 0x8b03_0041];
const PC: u64 = 0x1000;
const OTHER: u64 = 0x2000;
const ADDRESS: u64 = 7;
const X1: u8 = 1;
const X2: u8 = 2;
const X3: u8 = 3;
const SP: u8 = 31;
const ZERO_BLOCK: u64 = 64;
const RESERVATION: u64 = 72;
const MONITOR_CLOSED: [u8; 5] = [0x42, 0x7f, 0x37, 0x03, 0x48];

fn generics(isa: Isa) -> Generics {
    Generics { simd: true, table_ok: true, address: ADDRESS, isa }
}

fn op_of(word: u32) -> Op {
    Decoded::generic(word, PC, false).op
}

fn decoded(word: u32) -> A {
    atomic::decode(word).unwrap()
}

fn emitted(word: u32, isa: Isa, table: bool) -> (Vec<u8>, bool) {
    let op = op_of(word);
    let block = make_member(1, PC, &[op]).block;
    let mut stale = false;
    let (bytes, _) = with_emit(false, |e| {
        e.generics = generics(isa);
        e.table = table;
        let at = At { k: 0, pc: PC, b: &block, word: 0, self_loop: false };
        emit_op(e, &op, &at);
        stale = e.x.stale;
    });
    (bytes, stale)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

fn built(body: impl FnOnce(&mut Emit<'_>)) -> Vec<u8> {
    with_emit(false, body).0
}

fn lse() -> Isa {
    Isa(IMPLEMENTED)
}

#[test]
fn every_atomic_form_decodes_to_its_kind_size_registers_and_operation() {
    let cases = [
        (LDXR_X1_X2, A::new(AtomicKind::Ldxr, Width::Double, X1, X2)),
        (STXR_W3_X1_X2, A::new(AtomicKind::Stxr, Width::Double, X1, X2).with_source(X3)),
        (LDAR_W1_X2, A::new(AtomicKind::Ldar, Width::Word, X1, X2)),
        (STLR_X1_X2, A::new(AtomicKind::Stlr, Width::Double, X1, X2)),
        (CAS_X0_X1_X2, A::new(AtomicKind::Cas, Width::Double, X1, X2).with_source(0)),
        (LDADD_X0_X1_X2, A::new(AtomicKind::Ldop, Width::Double, X1, X2).with_source(0)),
        (
            SWP_X0_X1_X2,
            A::new(AtomicKind::Ldop, Width::Double, X1, X2)
                .with_source(0)
                .with_operation(AtomicOperation::Swap),
        ),
        (
            LDUMIN_X0_X1_X2,
            A::new(AtomicKind::Ldop, Width::Double, X1, X2)
                .with_source(0)
                .with_operation(AtomicOperation::UnsignedMin),
        ),
        (
            LDSMAXB_W0_W1_X2,
            A::new(AtomicKind::Ldop, Width::Byte, X1, X2)
                .with_source(0)
                .with_operation(AtomicOperation::SignedMax),
        ),
        (CLREX, A::new(AtomicKind::Clrex, Width::Byte, SP, SP)),
        (DMB_ISH, A::new(AtomicKind::Barrier, Width::Byte, SP, SP)),
        (DSB_SY, A::new(AtomicKind::Barrier, Width::Byte, SP, SP)),
        (ISB, A::new(AtomicKind::Isb, Width::Byte, SP, SP)),
        (DC_ZVA_X3, A::new(AtomicKind::Dczva, Width::Double, X3, SP)),
    ];
    for (word, expected) in cases {
        assert_eq!(atomic::decode(word), Some(expected), "{word:#x}");
    }
}

#[test]
fn pairs_cas_pairs_limited_order_forms_and_vector_forms_are_not_atomic_forms() {
    for word in NOT_ATOMIC {
        assert_eq!(atomic::decode(word), None, "{word:#x}");
    }
}

#[test]
fn the_native_class_of_an_atomic_word_is_atomic_and_of_a_pair_is_not() {
    assert_eq!(native_class(LDXR_X1_X2, PC, true), GenericClass::Atomic);
    assert_ne!(native_class(NOT_ATOMIC[0], PC, true), GenericClass::Atomic);
}

#[test]
fn a_register_that_is_the_zero_register_is_neither_read_nor_written() {
    let store = A::new(AtomicKind::Stxr, Width::Word, SP, X2).with_source(SP);
    assert_eq!(atomic::usage(&store), rd(X2));
    let swap = A::new(AtomicKind::Ldop, Width::Double, SP, X2).with_source(X1);
    assert_eq!(atomic::usage(&swap), rd(X2).with(rd(X1)));
    assert_eq!(atomic::usage(&swap).write, 0);
    assert_eq!(wr(ZR_SLOT).write, 0);
}

#[test]
fn each_kind_reads_and_writes_exactly_its_operands() {
    let base = rd(X2);
    assert_eq!(atomic::usage(&decoded(LDXR_X1_X2)), base.with(wr(X1)));
    assert_eq!(atomic::usage(&decoded(LDAR_W1_X2)), base.with(wr(X1)));
    assert_eq!(atomic::usage(&decoded(STLR_X1_X2)), base.with(rd(X1)));
    assert_eq!(atomic::usage(&decoded(STXR_W3_X1_X2)), base.with(rd(X1)).with(wr(X3)));
    assert_eq!(atomic::usage(&decoded(LDADD_X0_X1_X2)), base.with(rd(0)).with(wr(X1)));
    assert_eq!(atomic::usage(&decoded(CAS_X0_X1_X2)), base.with(rd(0)).with(rd(X1)).with(wr(0)));
    assert_eq!(atomic::usage(&decoded(DC_ZVA_X3)), rd(X3));
    for word in [CLREX, DMB_ISH, ISB] {
        assert_eq!(atomic::usage(&decoded(word)), crate::usage::Use::default());
    }
}

#[test]
fn only_the_large_system_extension_forms_depend_on_the_isa() {
    let off = Isa(0);
    for (word, needs_lse) in
        [(LDADD_X0_X1_X2, true), (CAS_X0_X1_X2, true), (LDXR_X1_X2, false), (DC_ZVA_X3, false)]
    {
        let a = decoded(word);
        assert!(atomic::enabled(lse(), &a));
        assert_eq!(atomic::enabled(off, &a), !needs_lse, "{word:#x}");
    }
}

#[test]
fn an_atomic_op_is_supported_with_and_without_a_table() {
    let op = op_of(LDADD_X0_X1_X2);
    assert!(supported(&Generics { simd: true, table_ok: false, ..generics(lse()) }, &op));
    assert!(supported(&generics(lse()), &op));
    assert_eq!(usage(&generics(lse()), &op), atomic::usage(&decoded(LDADD_X0_X1_X2)));
}

#[test]
fn a_disabled_lse_form_becomes_a_generic_call_or_a_hand_back_and_an_enabled_one_is_inline() {
    let (inline, inline_stale) = emitted(LDADD_X0_X1_X2, lse(), true);
    assert!(!contains(&inline, &[CALL]) && !inline.is_empty());
    assert!(!inline_stale);
    let (called, call_stale) = emitted(LDADD_X0_X1_X2, Isa(0), true);
    assert!(call_stale);
    assert!(called.len() > 2);
    let (handed_back, hand_stale) = emitted(LDADD_X0_X1_X2, Isa(0), false);
    assert!(!hand_stale);
    assert_ne!(handed_back, called);
    assert_ne!(handed_back, inline);
}

#[test]
fn an_exclusive_load_opens_the_monitor_and_an_exclusive_store_and_clrex_close_it() {
    let load = emitted(LDXR_X1_X2, Isa(0), true).0;
    assert!(!contains(&load, &MONITOR_CLOSED));
    let store = emitted(STXR_W3_X1_X2, Isa(0), true).0;
    assert!(contains(&store, &MONITOR_CLOSED));
    let clear = emitted(CLREX, Isa(0), true).0;
    assert_eq!(clear[clear.len() - MONITOR_CLOSED.len()..], MONITOR_CLOSED);
    let expected = built(|e| {
        e.get(crate::locals::L_CPU);
        e.k64(u64::MAX);
        e.mem(I64_STORE, QWORD_ALIGNMENT, RESERVATION);
    });
    assert_eq!(clear, expected);
}

#[test]
fn a_compare_and_swap_writes_the_old_value_to_rs_and_an_operation_into_the_zero_register_drops_it() {
    let cas = emitted(CAS_X0_X1_X2, lse(), true).0;
    assert_eq!(cas[cas.len() - 2..], [LOCAL_SET, u8::try_from(L_XBASE).unwrap()]);
    let into_zero = A::new(AtomicKind::Ldop, Width::Double, SP, X2).with_source(X1);
    let word = LDADD_X0_X1_X2 | 0x1f;
    assert_eq!(atomic::decode(word), Some(into_zero.with_source(0)));
    let (bytes, _) = emitted(word, lse(), true);
    assert_eq!(bytes.last(), Some(&DROP));
}

#[test]
fn the_minimum_and_maximum_forms_select_and_the_others_do_not() {
    let select = |word: u32| emitted(word, lse(), true).0.contains(&SELECT);
    assert!(select(LDSMAXB_W0_W1_X2));
    assert!(select(LDUMIN_X0_X1_X2));
    assert!(!select(LDADD_X0_X1_X2));
    assert!(!select(SWP_X0_X1_X2));
}

#[test]
fn a_zero_block_is_aligned_down_and_cleared_with_eight_stores() {
    let bytes = emitted(DC_ZVA_X3, Isa(0), true).0;
    let expected = built(|e| {
        e.get(L_XBASE + u32::from(X3));
        e.k64(!(ZERO_BLOCK - 1));
        e.op(I64_AND);
        e.set(L_VA);
    });
    assert!(bytes.starts_with(&expected));
    let stores = built(|e| {
        e.k64(0);
        e.mem(I64_STORE, QWORD_ALIGNMENT, ZERO_BLOCK - 8);
    });
    assert!(bytes.ends_with(&stores));
}

#[test]
fn a_barrier_costs_code_only_on_a_build_with_several_processors() {
    let barrier = emitted(DMB_ISH, Isa(0), true).0;
    assert_eq!(barrier.is_empty(), !kwemu_state::hart::SHARED_MEMORY);
    assert_eq!(emitted(ISB, Isa(0), true).0, Vec::<u8>::new());
}

#[test]
fn a_module_with_atomic_ops_is_emitted_and_not_delegated() {
    let ops =
        [filler(ADD), op_of(LDXR_X1_X2), op_of(STXR_W3_X1_X2), op_of(LDADD_X0_X1_X2), jump(Kind::B, OTHER)];
    let made = make_member(1, PC, &ops);
    let members =
        [Member { index: 1, block: made.block, ops: &ops, raw: RawWords::default(), after_call: false }];
    let mut buffer = fresh();
    let mut limit = usize::MAX;
    let result = emit_module(
        &mut buffer,
        CAP_AVAILABLE | CAP_TABLE,
        generics(lse()),
        &members,
        Form::Absolute,
        &mut limit,
    );
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(limit, ops.len());
    assert_ne!(result.err(), Some(ModuleError::Unsupported));
}

#[test]
fn the_enum_numbers_keep_their_values() {
    assert_eq!([Width::Byte as u8, Width::Half as u8, Width::Word as u8, Width::Double as u8], [0, 1, 2, 3]);
    assert_eq!(
        [
            AtomicKind::Ldar as u8,
            AtomicKind::Stlr as u8,
            AtomicKind::Ldxr as u8,
            AtomicKind::Stxr as u8,
            AtomicKind::Ldop as u8
        ],
        [0, 1, 2, 3, 4]
    );
    assert_eq!(
        [
            AtomicKind::Cas as u8,
            AtomicKind::Clrex as u8,
            AtomicKind::Dczva as u8,
            AtomicKind::Barrier as u8,
            AtomicKind::Isb as u8
        ],
        [5, 6, 7, 8, 9]
    );
    assert_eq!(AtomicOperation::Add as u32, 0);
    assert_eq!(AtomicOperation::UnsignedMin as u32, 7);
    assert_eq!(AtomicOperation::Swap as u32, 8);
}
