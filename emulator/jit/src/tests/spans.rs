use std::vec::Vec;

use kwemu_decode::{Kind, Op};
use kwemu_mmu::types::Block;
use kwemu_state::frame::SP_SLOT;

use super::with_emit;
use crate::dispatch::{Generics, begin_member, emit_op};
use crate::locals::N_CACHE;
use crate::spans::{MAX_SPAN_BYTES, Role, Spans};
use crate::usage::At;

const BASE: u8 = 1;
const FRAME_BASE: u8 = 28;
const OTHER_BASE: u8 = 6;
const INDEX: u8 = 5;
const WORD_BYTES: i64 = 8;
const PAIR_BYTES: i64 = 16;
const FAR_APART: i64 = 1024;
const PC: u64 = 0x40_0000;
const INSTRUCTION_BYTES: u64 = 4;
const FRAME_BYTES: i64 = 64;
const FRAME_STEP: i64 = 16;
const POST_STEP: i64 = 16;
const ADD_STEP: i64 = 32;

fn ldr(a: u8, b: u8, offset: i64) -> Op {
    Op { a, b, imm: offset.cast_unsigned(), ..Op::of(Kind::Ldr64I) }
}

fn str(a: u8, b: u8, offset: i64) -> Op {
    Op { a, b, imm: offset.cast_unsigned(), ..Op::of(Kind::Str64I) }
}

fn ldr_register(a: u8, b: u8, index: u8) -> Op {
    Op { a, b, c: index, imm: u64::MAX, ..Op::of(Kind::Ldr64R) }
}

fn ldr_pre(a: u8, b: u8, offset: i64) -> Op {
    Op { a, b, f: 1, imm: offset.cast_unsigned(), ..Op::of(Kind::Ldr64W) }
}

fn ldr_post(a: u8, b: u8, offset: i64) -> Op {
    Op { a, b, f: 0, imm: offset.cast_unsigned(), ..Op::of(Kind::Ldr64W) }
}

fn stp_pre(a: u8, c: u8, b: u8, offset: i64) -> Op {
    Op { a, b, c, e: 1, imm: offset.cast_unsigned(), ..Op::of(Kind::Stp64W) }
}

fn stp(a: u8, c: u8, b: u8, offset: i64) -> Op {
    Op { a, b, c, imm: offset.cast_unsigned(), ..Op::of(Kind::Stp64) }
}

fn constant(a: u8) -> Op {
    Op { a, imm: PC, ..Op::of(Kind::Movi) }
}

fn add_to_register(register: u8, step: i64) -> Op {
    Op { a: register, b: register, imm: step.cast_unsigned(), ..Op::of(Kind::AddI) }
}

fn call_out() -> Op {
    Op { imm: PC, ..Op::of(Kind::Generic) }
}

fn plan(ops: &[Op]) -> Vec<Role> {
    let mut spans = Spans::new();
    spans.plan(&Generics::NONE, ops);
    (0..ops.len()).map(|k| spans.role(k)).collect()
}

fn anchor(slot: u8, start: i32, span: u16, at: u16, write: bool) -> Role {
    Role::Anchor { slot, start, span, at, write }
}

fn shared(slot: u8, at: u16) -> Role {
    Role::Shared { slot, at }
}

#[test]
fn two_loads_off_one_base_share_one_check_over_the_bytes_they_touch() {
    let roles = plan(&[ldr(0, BASE, 8), ldr(2, BASE, 16)]);
    assert_eq!(roles, [anchor(0, 8, 16, 0, false), shared(0, 8)]);
}

#[test]
fn one_store_makes_the_shared_check_a_write_check() {
    let roles = plan(&[ldr(0, BASE, 0), str(2, BASE, 8)]);
    assert_eq!(roles, [anchor(0, 0, 16, 0, true), shared(0, 8)]);
}

#[test]
fn the_check_starts_at_the_lowest_offset_even_when_the_first_access_is_higher() {
    let roles = plan(&[ldr(0, BASE, 64), ldr(2, BASE, 8)]);
    assert_eq!(roles, [anchor(0, 8, 64, 56, false), shared(0, 0)]);
}

#[test]
fn accesses_that_would_stretch_the_span_past_the_limit_do_not_share() {
    let limit = MAX_SPAN_BYTES - WORD_BYTES;
    let fits = plan(&[ldr(0, BASE, 0), ldr(2, BASE, limit)]);
    assert_eq!(fits[1], shared(0, 248));
    let stretches = plan(&[ldr(0, BASE, 0), ldr(2, BASE, limit + 1)]);
    assert_eq!(stretches, [Role::Alone, Role::Alone]);
}

#[test]
fn a_far_access_neither_joins_nor_blocks_a_nearer_one_after_it() {
    let roles = plan(&[ldr(0, BASE, 0), ldr(2, BASE, FAR_APART), ldr(3, BASE, WORD_BYTES)]);
    assert_eq!(roles, [anchor(0, 0, 16, 0, false), Role::Alone, shared(0, 8)]);
}

#[test]
fn a_write_to_the_base_ends_the_cluster_and_the_old_value_is_not_reused() {
    let roles = plan(&[ldr(0, BASE, 0), constant(BASE), ldr(2, BASE, 8), ldr(3, BASE, 16)]);
    assert_eq!(roles[0], Role::Alone);
    assert_eq!(roles[2..], [anchor(0, 8, 16, 0, false), shared(0, 8)]);
}

#[test]
fn a_load_into_the_base_still_reads_through_the_old_value_but_ends_the_cluster() {
    let roles = plan(&[ldr(0, BASE, 0), ldr(BASE, BASE, 8), ldr(2, BASE, 16)]);
    assert_eq!(roles, [anchor(0, 0, 16, 0, false), shared(0, 8), Role::Alone]);
}

#[test]
fn a_writeback_form_that_loads_into_its_own_base_moves_it_by_an_unknown_amount() {
    let roles = plan(&[ldr(0, BASE, 0), ldr_pre(BASE, BASE, 8), ldr(2, BASE, 16)]);
    assert_eq!(roles, [anchor(0, 0, 16, 0, false), shared(0, 8), Role::Alone]);
}

#[test]
fn a_pre_index_frame_setup_followed_by_stores_off_one_base_is_one_check() {
    let roles = plan(&[
        stp_pre(29, 30, FRAME_BASE, -FRAME_BYTES),
        stp(19, 20, FRAME_BASE, FRAME_STEP),
        stp(21, 22, FRAME_BASE, 2 * FRAME_STEP),
    ]);
    let start = i32::try_from(-FRAME_BYTES).unwrap();
    let span = u16::try_from(3 * PAIR_BYTES).unwrap();
    assert_eq!(
        roles,
        [
            anchor(0, start, span, 0, true),
            shared(0, u16::try_from(FRAME_STEP).unwrap()),
            shared(0, u16::try_from(2 * FRAME_STEP).unwrap())
        ]
    );
}

#[test]
fn a_post_index_access_uses_the_base_before_its_step_and_the_next_one_after_it() {
    let roles = plan(&[ldr_post(0, BASE, POST_STEP), ldr(2, BASE, 0)]);
    let span = u16::try_from(POST_STEP + WORD_BYTES).unwrap();
    assert_eq!(roles, [anchor(0, 0, span, 0, false), shared(0, u16::try_from(POST_STEP).unwrap())]);
}

#[test]
fn an_immediate_added_to_the_base_register_moves_every_later_offset_by_that_amount() {
    let roles =
        plan(&[ldr(0, FRAME_BASE, 0), add_to_register(FRAME_BASE, -ADD_STEP), ldr(2, FRAME_BASE, ADD_STEP)]);
    let span = u16::try_from(WORD_BYTES).unwrap();
    assert_eq!(roles, [anchor(0, 0, span, 0, false), Role::Alone, shared(0, 0)]);
}

#[test]
fn the_stack_pointer_is_never_a_base_that_shares_a_check() {
    let roles = plan(&[ldr(0, SP_SLOT, 0), ldr(2, SP_SLOT, 8), stp(3, 4, SP_SLOT, 16)]);
    assert_eq!(roles, [Role::Alone; 3]);
}

#[test]
fn a_call_out_ends_every_cluster() {
    let roles =
        plan(&[ldr(0, BASE, 0), ldr(2, OTHER_BASE, 0), call_out(), ldr(3, BASE, 8), ldr(4, OTHER_BASE, 8)]);
    assert_eq!(roles, [Role::Alone; 5]);
}

#[test]
fn a_branch_ends_every_cluster() {
    let roles = plan(&[ldr(0, BASE, 0), Op::of(Kind::B), ldr(3, BASE, 8)]);
    assert_eq!(roles, [Role::Alone; 3]);
}

#[test]
fn a_register_offset_access_is_never_shared_and_does_not_break_the_cluster_around_it() {
    let roles = plan(&[ldr(0, BASE, 0), ldr_register(2, BASE, INDEX), ldr(3, BASE, 8)]);
    assert_eq!(roles, [anchor(0, 0, 16, 0, false), Role::Alone, shared(0, 8)]);
}

#[test]
fn different_bases_get_different_cache_slots_and_interleave() {
    let roles = plan(&[ldr(0, BASE, 0), ldr(2, OTHER_BASE, 0), ldr(3, BASE, 8), ldr(4, OTHER_BASE, 8)]);
    assert_eq!(roles, [anchor(0, 0, 16, 0, false), anchor(1, 0, 16, 0, false), shared(0, 8), shared(1, 8)]);
}

#[test]
fn a_base_without_a_free_slot_keeps_its_own_checks_until_a_slot_is_released() {
    let bases: Vec<u8> = (BASE..).take(N_CACHE + 1).collect();
    let mut ops: Vec<Op> = bases.iter().map(|base| ldr(0, *base, 0)).collect();
    ops.extend(bases.iter().map(|base| ldr(0, *base, WORD_BYTES)));
    let roles = plan(&ops);
    let starved = bases.len() - 1;
    assert_eq!(roles[starved], Role::Alone);
    assert_eq!(roles[starved + bases.len()], Role::Alone);
    assert!(matches!(roles[0], Role::Anchor { .. }));
}

#[test]
fn a_slot_is_reused_once_the_last_access_of_its_cluster_has_run() {
    let ops = [ldr(0, BASE, 0), ldr(2, BASE, 8), ldr(3, OTHER_BASE, 0), ldr(4, OTHER_BASE, 8)];
    let roles = plan(&ops);
    assert_eq!(roles[2], anchor(0, 0, 16, 0, false));
    assert_eq!(roles[3], shared(0, 8));
}

fn counts_for(ops: &[Op], mem32: bool) -> (u32, u32, usize) {
    let block = Block::default();
    let mut counts = (0, 0);
    let (bytes, ok) = with_emit(mem32, |e| {
        begin_member(e, ops);
        let mut pc = PC;
        for (k, op) in ops.iter().enumerate() {
            let at = At { k, pc, b: &block, word: 0, self_loop: false };
            emit_op(e, op, &at);
            pc += INSTRUCTION_BYTES;
        }
        counts = (e.x.checks, e.x.shared);
    });
    assert!(ok);
    (counts.0, counts.1, bytes.len())
}

#[test]
fn a_shared_access_emits_no_check_and_the_counters_say_so() {
    for mem32 in [false, true] {
        let alone = counts_for(&[ldr(0, BASE, 0)], mem32);
        let pair = counts_for(&[ldr(0, BASE, 0), ldr(2, BASE, 8)], mem32);
        let apart = counts_for(&[ldr(0, BASE, 0), ldr(2, BASE, FAR_APART)], mem32);
        assert_eq!((alone.0, alone.1), (1, 0));
        assert_eq!((pair.0, pair.1), (1, 1));
        assert_eq!((apart.0, apart.1), (2, 0));
        assert!(pair.2 < apart.2, "a shared check must make the module smaller: {pair:?} {apart:?}");
    }
}
