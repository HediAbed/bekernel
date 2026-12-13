use kwemu_state::isa::Isa;
use std::boxed::Box;
use std::vec;
use std::vec::Vec;

use kwemu_decode::{Kind, Op, RETURN_FORM};
use kwemu_state::abi::SLOT_BYTES;
use kwemu_state::frame::TPIDR_SLOT;

use super::fresh;
use crate::dispatch::{Generics, supported, usage};
use crate::emit::{BUF_SIZE, CALL_INDIRECT, Emit};
use crate::locals::{L_JL, L_NEXT, L_NPC};
use crate::offsets::{BLOCK_BYTES, BLOCKS_OFF, SEEN_EPOCH_OFF, XTLB_BYTES};
use crate::placement::absolute_exec_set;
use crate::test_support::block::{
    BODY_WORDS, BlockCase, Env, WORD_DIRECT_HOPS, WORD_DISPATCHED_HOPS, run_body,
};
use crate::test_support::block_ops::{
    ADD, LOAD, always, as_side_exit, bcond, cbz, condition, filler, followed, indirect, jump, make_member,
    tbz,
};
use crate::test_support::program::FLAG_TABLE;
use crate::wasm::{I32_CONST, I64_ADD, I64_EQ, I64_LOAD, IF, LOCAL_GET, LOCAL_SET, LOOP, SELECT, VOID_T};

const OWN: u64 = 0x1000;
const OTHER: u64 = 0x2000;
const THIRD: u64 = 0x3000;
const FALL: u64 = OWN + 2 * 4;
const FAR: u64 = 0x7000_0000;
const GENERIC_ADDRESS: u64 = 5;
const WORD_ZERO_LOAD: u32 = 0xf940_001f;
const VECTOR_ADD_WORD: u32 = 0x4e20_8400;

fn env() -> Env {
    Env { address: GENERIC_ADDRESS }
}

fn call_op() -> Op {
    Op { d: 1, e: 2, f: 3, g: 4, ..Op::of(Kind::Generic) }
}

fn run(case: &BlockCase) -> (Vec<u8>, [u64; BODY_WORDS]) {
    let mut buffer: Box<[u8; BUF_SIZE]> = fresh();
    let words = run_body(&mut buffer, case, env());
    let length = usize::try_from(words[1]).unwrap_or_default();
    (buffer[..length].to_vec(), words)
}

fn bytes_of(case: &BlockCase) -> Vec<u8> {
    run(case).0
}

fn solo(caps: u32, ops: &[Op]) -> BlockCase {
    let mut case = BlockCase::new(caps);
    case.push(make_member(1, OWN, ops));
    case
}

fn pair(caps: u32, first: &[Op], second: &[Op]) -> BlockCase {
    let mut case = BlockCase::new(caps);
    case.push(make_member(1, OWN, first));
    case.push(make_member(2, OTHER, second));
    case
}

fn k64(value: u64) -> Vec<u8> {
    let mut buffer = fresh();
    let mut emit = Emit::new(&mut buffer, false);
    emit.k64(value);
    let length = emit.pos;
    buffer[..length].to_vec()
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}

fn count(haystack: &[u8], needle: &[u8]) -> usize {
    haystack.windows(needle.len()).filter(|window| *window == needle).count()
}

fn local(opcode: u8, index: u32) -> [u8; 2] {
    [opcode, u8::try_from(index).unwrap_or_default()]
}

#[test]
fn a_conditional_terminator_pushes_taken_and_fall_through_then_selects() {
    let bytes = bytes_of(&solo(0, &[filler(ADD), condition(0, OTHER)]));
    let taken = find(&bytes, &k64(OTHER)).unwrap();
    let fall = find(&bytes[taken..], &k64(OWN + 2 * 4)).unwrap() + taken;
    let select = find(&bytes[fall..], &[SELECT]).unwrap();
    assert!(select > 0);
    assert!(find(&bytes[fall + select..], &local(LOCAL_SET, L_NPC)).is_some());
}

#[test]
fn an_always_condition_is_taken_without_reading_the_flags() {
    let always_bytes = bytes_of(&solo(0, &[always(OTHER)]));
    let never_bytes = bytes_of(&solo(0, &[bcond(0x1234, OTHER)]));
    assert!(always_bytes.len() < never_bytes.len());
}

#[test]
fn cbz_in_word_form_wraps_and_in_wide_form_does_not() {
    let wide = bytes_of(&solo(0, &[cbz(1, false, false, OTHER)]));
    let word = bytes_of(&solo(0, &[cbz(1, true, false, OTHER)]));
    assert_eq!(word.len(), wide.len() + 1);
    let inverted = bytes_of(&solo(0, &[cbz(1, false, true, OTHER)]));
    assert_eq!(inverted.len(), wide.len() + 1);
}

#[test]
fn tbz_tests_the_bit_given_modulo_sixty_four() {
    let low = bytes_of(&solo(0, &[tbz(1, 1, false, OTHER)]));
    let wrapped = bytes_of(&solo(0, &[tbz(1, 65, false, OTHER)]));
    assert_eq!(low, wrapped);
    let high = bytes_of(&solo(0, &[tbz(1, 40, false, OTHER)]));
    assert!(find(&high, &k64(1 << 40)).is_some());
}

#[test]
fn a_terminator_that_branches_to_its_own_start_becomes_a_loop() {
    let looping = bytes_of(&solo(0, &[filler(ADD), cbz(1, false, false, OWN)]));
    let plain = bytes_of(&solo(0, &[filler(ADD), cbz(1, false, false, OTHER)]));
    assert_eq!(count(&looping, &[LOOP, VOID_T]), count(&plain, &[LOOP, VOID_T]) + 1);
}

#[test]
fn a_bl_sets_the_link_register_to_the_end_of_the_block() {
    let bytes = bytes_of(&solo(0, &[filler(ADD), jump(Kind::Bl, OTHER)]));
    assert!(find(&bytes, &k64(OWN + 2 * 4)).is_some());
    let plain = bytes_of(&solo(0, &[filler(ADD), jump(Kind::B, OTHER)]));
    assert!(find(&plain, &k64(OWN + 2 * 4)).is_none());
}

#[test]
fn a_followed_bl_links_through_the_page_base_and_the_stored_offset() {
    let step = followed(true, OWN + 0x400, OWN + 4, OWN);
    assert_eq!(step.kind, Kind::BlF);
    let bytes = bytes_of(&solo(0, &[step, filler(ADD)]));
    assert!(find(&bytes, &k64(OWN + 4)).is_some());
    assert!(
        bytes_of(&solo(0, &[followed(false, OWN + 0x400, OWN + 4, OWN), filler(ADD)])).len() < bytes.len()
    );
}

#[test]
fn a_blr_reads_its_target_before_it_writes_the_link_register() {
    let bytes = bytes_of(&solo(0, &[indirect(Kind::Blr, 30)]));
    let target = find(&bytes, &local(LOCAL_SET, L_NPC)).unwrap();
    let link = find(&bytes, &k64(OWN + 4)).unwrap();
    assert!(target < link);
}

#[test]
fn a_side_exit_outside_a_region_leaves_with_its_op_number_added_to_the_side_code() {
    let side = as_side_exit(&condition(0, FAR));
    let early = bytes_of(&solo(0, &[side, filler(ADD), filler(ADD), jump(Kind::B, OWN)]));
    let late = bytes_of(&solo(0, &[filler(ADD), filler(ADD), side, jump(Kind::B, OWN)]));
    let code_of = |k: u64| {
        let mut bytes = k64(128 + k);
        bytes.extend(local(LOCAL_SET, 5));
        bytes
    };
    assert!(find(&early, &code_of(0)).is_some());
    assert!(find(&late, &code_of(2)).is_some());
}

#[test]
fn a_region_side_exit_refunds_the_rest_of_the_member_and_goes_to_a_member_when_the_target_is_one() {
    let side = as_side_exit(&condition(0, OTHER));
    let ops = [side, filler(ADD), filler(ADD), jump(Kind::B, OWN)];
    let bytes = bytes_of(&pair(0, &ops, &[filler(LOAD), jump(Kind::B, OWN)]));
    let mut refund = local(LOCAL_GET, L_JL).to_vec();
    refund.extend(k64(3));
    refund.push(I64_ADD);
    refund.extend(local(LOCAL_SET, L_JL));
    assert!(find(&bytes, &refund).is_some());
    let mut hop = k64(2);
    hop.extend(local(LOCAL_SET, L_NEXT));
    assert!(find(&bytes, &hop).is_none());
    let (_, words) = run(&pair(0, &ops, &[filler(LOAD), jump(Kind::B, OWN)]));
    assert_eq!(words[WORD_DIRECT_HOPS], 1);
}

#[test]
fn a_region_side_exit_from_the_last_instruction_refunds_nothing() {
    let side = as_side_exit(&condition(0, FAR));
    let with_refund =
        bytes_of(&pair(0, &[side, filler(ADD), jump(Kind::B, OWN)], &[filler(LOAD), jump(Kind::B, OWN)]));
    let without =
        bytes_of(&pair(0, &[filler(ADD), side, jump(Kind::B, OWN)], &[filler(LOAD), jump(Kind::B, OWN)]));
    let mut refund = local(LOCAL_GET, L_JL).to_vec();
    refund.extend(k64(2));
    refund.push(I64_ADD);
    assert!(find(&with_refund, &refund).is_some());
    let mut none = local(LOCAL_GET, L_JL).to_vec();
    none.extend(k64(0));
    assert!(find(&without, &none).is_none());
}

#[test]
fn an_indirect_jump_in_a_region_is_compared_with_every_member() {
    let mut case = BlockCase::new(0);
    case.push(make_member(1, OWN, &[indirect(Kind::Br, 1)]));
    case.push(make_member(2, OTHER, &[filler(ADD), jump(Kind::B, OWN)]));
    case.push(make_member(3, THIRD, &[filler(LOAD), jump(Kind::B, OWN)]));
    let bytes = bytes_of(&case);
    let mut compare = local(LOCAL_GET, L_NPC).to_vec();
    compare.extend(k64(THIRD));
    compare.extend([I64_EQ, IF]);
    assert!(find(&bytes, &compare).is_some());
    assert_eq!(count(&bytes, &[I64_EQ, IF]), 3);
}

fn a_return(register: u8) -> Op {
    Op { d: RETURN_FORM, ..indirect(Kind::Br, register) }
}

fn compares_with(bytes: &[u8], pc: u64) -> bool {
    let mut compare = local(LOCAL_GET, L_NPC).to_vec();
    compare.extend(k64(pc));
    compare.extend([I64_EQ, IF]);
    find(bytes, &compare).is_some()
}

#[test]
fn a_return_in_a_region_is_compared_only_with_members_that_follow_a_call() {
    let mut case = BlockCase::new(0);
    case.push(make_member(1, OWN, &[a_return(1)]));
    case.push(make_member(2, OTHER, &[filler(ADD), jump(Kind::B, OWN)]).following_a_call());
    case.push(make_member(3, THIRD, &[filler(LOAD), jump(Kind::B, OWN)]));
    let bytes = bytes_of(&case);
    assert!(compares_with(&bytes, OTHER));
    assert!(!compares_with(&bytes, THIRD));
    assert!(!compares_with(&bytes, OWN));
    assert_eq!(count(&bytes, &[I64_EQ, IF]), 1);
}

#[test]
fn a_return_in_a_region_without_a_call_return_site_is_compared_with_nothing() {
    let mut case = BlockCase::new(0);
    case.push(make_member(1, OWN, &[a_return(1)]));
    case.push(make_member(2, OTHER, &[filler(ADD), jump(Kind::B, OWN)]));
    assert_eq!(count(&bytes_of(&case), &[I64_EQ, IF]), 0);
}

#[test]
fn an_indirect_call_in_a_region_is_still_compared_with_every_member() {
    let mut case = BlockCase::new(0);
    case.push(make_member(1, OWN, &[indirect(Kind::Blr, 1)]));
    case.push(make_member(2, OTHER, &[filler(ADD), jump(Kind::B, OWN)]));
    case.push(make_member(3, THIRD, &[filler(LOAD), jump(Kind::B, OWN)]));
    assert_eq!(count(&bytes_of(&case), &[I64_EQ, IF]), 3);
}

fn hops_of(case: &BlockCase) -> (u64, u64) {
    let (_, words) = run(case);
    (words[WORD_DIRECT_HOPS], words[WORD_DISPATCHED_HOPS])
}

#[test]
fn a_direct_branch_to_a_later_member_leaves_by_a_forward_branch_and_to_an_earlier_one_by_the_dispatch_index()
{
    let bytes = bytes_of(&pair(0, &[jump(Kind::B, OTHER)], &[filler(ADD), jump(Kind::B, OWN)]));
    let mut forward = k64(2);
    forward.extend(local(LOCAL_SET, L_NEXT));
    assert!(find(&bytes, &forward).is_none());
    let mut backward = k64(0);
    backward.extend(local(LOCAL_SET, L_NEXT));
    assert!(find(&bytes, &backward).is_some());
    assert_eq!(hops_of(&pair(0, &[jump(Kind::B, OTHER)], &[filler(ADD), jump(Kind::B, OWN)])), (1, 1));
}

#[test]
fn a_branch_to_a_pc_outside_the_region_is_no_hop() {
    assert_eq!(hops_of(&pair(0, &[jump(Kind::B, FAR)], &[filler(ADD), jump(Kind::B, FAR)])), (0, 0));
}

#[test]
fn a_conditional_between_two_members_needs_no_select_and_no_pc_comparison() {
    let ops = [filler(ADD), condition(0, THIRD)];
    let mut case = BlockCase::new(0);
    case.push(make_member(1, OWN, &ops));
    case.push(make_member(2, THIRD, &[filler(LOAD), jump(Kind::B, OWN)]));
    case.push(make_member(3, FALL, &[filler(LOAD), jump(Kind::B, OWN)]));
    let bytes = bytes_of(&case);
    assert_eq!(count(&bytes, &[SELECT]), 0);
    assert_eq!(count(&bytes, &[I64_EQ, IF]), 0);
    assert_eq!(hops_of(&case), (2, 2));
}

#[test]
fn a_conditional_with_one_member_target_still_leaves_by_the_other_one() {
    let with_member = |target: u64, member_pc: u64| {
        let mut case = BlockCase::new(0);
        case.push(make_member(1, OWN, &[filler(ADD), condition(0, target)]));
        case.push(make_member(2, member_pc, &[filler(LOAD), jump(Kind::B, FAR)]));
        case
    };
    let fall_is_member = with_member(FAR, FALL);
    let target_is_member = with_member(OTHER, OTHER);
    assert_eq!(hops_of(&fall_is_member), (1, 0));
    assert_eq!(hops_of(&target_is_member), (1, 0));
    let mut fall_exit = k64(FAR);
    fall_exit.extend(local(LOCAL_SET, L_NPC));
    assert!(find(&bytes_of(&fall_is_member), &fall_exit).is_some());
    let mut target_exit = k64(FALL);
    target_exit.extend(local(LOCAL_SET, L_NPC));
    assert!(find(&bytes_of(&target_is_member), &target_exit).is_some());
}

#[test]
fn a_guest_self_loop_branches_back_to_its_own_member_loop() {
    let looping =
        bytes_of(&pair(0, &[filler(ADD), cbz(1, false, false, OWN)], &[filler(LOAD), jump(Kind::B, OWN)]));
    let leaving =
        bytes_of(&pair(0, &[filler(ADD), cbz(1, false, false, FAR)], &[filler(LOAD), jump(Kind::B, OWN)]));
    assert!(looping.len() > leaving.len());
}

#[test]
fn the_dispatch_table_has_two_entries_per_member_and_defaults_to_the_last() {
    let bytes = bytes_of(&pair(0, &[jump(Kind::B, OTHER)], &[jump(Kind::B, OWN)]));
    assert!(find(&bytes, &[0x0e, 4, 0, 1, 2, 3, 3]).is_some());
}

#[test]
fn a_generic_op_becomes_a_table_call_only_when_the_host_offers_the_table() {
    let with_table = bytes_of(&solo(FLAG_TABLE, &[filler(ADD), call_op()]));
    let without = bytes_of(&solo(0, &[filler(ADD), call_op()]));
    assert_eq!(count(&with_table, &[CALL_INDIRECT]), 1);
    assert_eq!(count(&without, &[CALL_INDIRECT]), 0);
    let address = {
        let mut buffer = fresh();
        let mut emit = Emit::new(&mut buffer, false);
        emit.k64(GENERIC_ADDRESS);
        let length = emit.pos;
        buffer[..length].to_vec()
    };
    assert!(find(&with_table, &address).is_some());
}

#[test]
fn a_load_into_the_zero_register_is_a_load_and_not_a_call() {
    let zero = Op { d: 0x1f, e: 0, f: 0x40, g: 0xf9, imm: OWN, ..Op::of(Kind::Generic) };
    let word = u32::from_le_bytes([zero.d, zero.e, zero.f, zero.g]);
    assert_eq!(word, WORD_ZERO_LOAD);
    let (bytes, words) = run(&solo(FLAG_TABLE, &[zero, filler(ADD)]));
    assert_eq!(count(&bytes, &[CALL_INDIRECT]), 0);
    assert_eq!(words[0], 0);
}

#[test]
fn the_register_locals_are_stale_after_a_call_until_the_next_op_reloads_them() {
    let (_, after_call) = run(&solo(FLAG_TABLE, &[filler(ADD), call_op()]));
    assert!(after_call[9] & (1 << 8) != 0);
    let (_, after_reload) = run(&solo(FLAG_TABLE, &[call_op(), filler(ADD)]));
    assert_eq!(after_reload[9] & (1 << 8), 0);
}

#[test]
fn support_for_a_generic_op_follows_the_table_and_the_class() {
    let call = call_op();
    let table = Generics { simd: true, table_ok: true, address: 0, isa: Isa(0) };
    let none = Generics { simd: true, table_ok: false, address: 0, isa: Isa(0) };
    assert!(supported(&table, &call));
    assert!(!supported(&none, &call));
    let vector = kwemu_decode::decode(VECTOR_ADD_WORD, 0, kwemu_decode::SMP).op;
    assert!(supported(&none, &vector));
    assert_eq!(usage(&table, &call).write, 0);
}

#[test]
fn the_epoch_is_polled_only_where_several_processors_exist() {
    let bytes = bytes_of(&solo(0, &[filler(ADD), cbz(1, false, false, OWN)]));
    let mut buffer = fresh();
    let mut emit = Emit::new(&mut buffer, false);
    emit.mem(I64_LOAD, 3, SEEN_EPOCH_OFF);
    let length = emit.pos;
    let seen = buffer[..length].to_vec();
    assert_eq!(find(&bytes, &seen).is_some(), cfg!(feature = "multi-cpu"));
}

#[test]
fn the_member_block_address_and_the_exec_tlb_set_come_from_the_layout_contract() {
    assert_eq!(BLOCKS_OFF, 72 + 165_568);
    assert_eq!(BLOCK_BYTES, 56);
    assert_eq!(XTLB_BYTES, 32);
    let set = absolute_exec_set(0x1000_0000_0000);
    assert_eq!(set, absolute_exec_set(0x1000_0000_0000 + 1024 * 4096));
    assert_ne!(set, absolute_exec_set(0x1000_0000_0000 + 4096));
}

#[test]
fn every_member_checks_its_own_block_in_the_dispatch_prologue() {
    let mut case = pair(0, &[jump(Kind::B, OTHER)], &[jump(Kind::B, OWN)]);
    case.members[0].block.op = 0x1234;
    case.members[1].block.op = 0x4321;
    let bytes = bytes_of(&case);
    let mut first = vec![I32_CONST];
    first.extend(sleb_of(0x1234));
    assert!(find(&bytes, &first).is_some());
    let mut second = vec![I32_CONST];
    second.extend(sleb_of(0x4321));
    assert!(find(&bytes, &second).is_some());
}

fn sleb_of(value: i64) -> Vec<u8> {
    let mut buffer = fresh();
    let mut emit = Emit::new(&mut buffer, false);
    emit.sleb(value);
    let length = emit.pos;
    buffer[..length].to_vec()
}

#[test]
fn a_member_that_is_not_the_first_still_loads_its_own_block_address() {
    let case = pair(0, &[jump(Kind::B, OTHER)], &[jump(Kind::B, OWN)]);
    let address = BLOCKS_OFF + u64::from(case.members[1].index) * BLOCK_BYTES;
    let mut expected = local(LOCAL_GET, 1).to_vec();
    expected.extend(k64(address));
    expected.push(I64_ADD);
    assert!(find(&bytes_of(&case), &expected).is_some());
}

const LEB_PAYLOAD: usize = 0x7f;
const LEB_MORE: usize = 0x80;
const LEB_SHIFT: u32 = 7;

fn offset_leb(offset: usize) -> [u8; 2] {
    let low = u8::try_from((offset & LEB_PAYLOAD) | LEB_MORE).unwrap_or_default();
    let high = u8::try_from(offset >> LEB_SHIFT).unwrap_or_default();
    [low, high]
}

fn thread_pointer_load() -> [u8; 4] {
    let offset = offset_leb(TPIDR_SLOT as usize * SLOT_BYTES);
    [I64_LOAD, crate::slots::QWORD_ALIGNMENT, offset[0], offset[1]]
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

#[test]
fn a_block_that_only_writes_the_thread_pointer_still_loads_and_stores_it() {
    let write = Op { a: TPIDR_SLOT, ..filler(ADD) };
    let bytes = bytes_of(&solo(0, &[write, jump(Kind::B, OTHER)]));
    assert!(contains(&bytes, &thread_pointer_load()));
    let untouched = bytes_of(&solo(0, &[filler(ADD), jump(Kind::B, OTHER)]));
    assert!(!contains(&untouched, &thread_pointer_load()));
}
