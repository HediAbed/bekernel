use kwemu_state::isa::Isa;
use std::boxed::Box;
use std::vec::Vec;

use kwemu_decode::{Kind, Op};

use super::fresh;
use crate::chain::ChainExit;
use crate::dispatch::Generics;
use crate::emit::BUF_SIZE;
use crate::member::chain_exit;
use crate::module::{
    CAP_AVAILABLE, CAP_MEM32, CAP_SHARED, CAP_SIMD, CAP_TABLE, CAP_TAIL, Form, ModuleError, chaining,
    emit_module,
};
use crate::region::Member;
use crate::test_support::block_ops::{ADD, LOAD, filler, jump, make_member};
use kwemu_mmu::raw::RawWords;

const OWN: u64 = 0x1000;
const OTHER: u64 = 0x2000;
const ADDRESS: u64 = 7;
const PADDED_LENGTH_BYTES: usize = 5;
const MAGIC: [u8; 8] = [0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
const IMPORT_SECTION_AT: usize = 26;
const SHARED_SIZE: u8 = 0x12;
const PLAIN_SIZE: u8 = 0x0f;
const TABLE_SIZE: u8 = 14;
const UNSHAREABLE_STRIDE: u64 = 512;

fn generics(table: bool) -> Generics {
    Generics { simd: true, table_ok: table, address: ADDRESS, isa: Isa(0) }
}

fn generic_with(first: u8) -> Op {
    Op { d: first, imm: OWN, ..Op::of(Kind::Generic) }
}

fn emitted(
    caps: u32,
    members: &[Member<'_>],
    limit: &mut usize,
) -> (Result<usize, ModuleError>, Box<[u8; BUF_SIZE]>) {
    let mut buffer = fresh();
    buffer.fill(0xaa);
    let table = caps & CAP_AVAILABLE != 0 && caps & CAP_TABLE != 0;
    let result = emit_module(&mut buffer, caps, generics(table), members, Form::Absolute, limit);
    (result.map(|emitted| emitted.length), buffer)
}

fn member_of(index: u32, pc: u64, ops: &[Op]) -> Member<'_> {
    let made = make_member(index, pc, ops);
    Member { index, block: made.block, ops, raw: RawWords::default(), after_call: false }
}

fn simple() -> Vec<Op> {
    std::vec![filler(ADD), filler(LOAD), jump(Kind::B, OTHER)]
}

#[test]
fn a_module_starts_with_the_magic_and_the_two_function_types_and_ends_at_the_reported_length() {
    let ops = simple();
    let members = [member_of(1, OWN, &ops)];
    let mut limit = usize::MAX;
    let (result, buffer) = emitted(0, &members, &mut limit);
    let length = result.unwrap();
    assert_eq!(buffer[..MAGIC.len()], MAGIC);
    assert_eq!(buffer[length], 0xaa);
    assert_eq!(limit, ops.len());
}

#[test]
fn the_import_section_follows_the_memory_kind_and_the_table() {
    let ops = simple();
    let members = [member_of(1, OWN, &ops)];
    let sizes = [
        (0, PLAIN_SIZE),
        (CAP_SHARED, SHARED_SIZE),
        (CAP_AVAILABLE | CAP_TABLE, PLAIN_SIZE + TABLE_SIZE),
        (CAP_SHARED | CAP_AVAILABLE | CAP_TABLE | CAP_MEM32 | CAP_SIMD, SHARED_SIZE + TABLE_SIZE),
    ];
    for (caps, size) in sizes {
        let mut limit = usize::MAX;
        let (result, buffer) = emitted(caps, &members, &mut limit);
        assert!(result.is_ok());
        assert_eq!(buffer[IMPORT_SECTION_AT], 0x02);
        assert_eq!(buffer[IMPORT_SECTION_AT + 1], size);
    }
}

#[test]
fn the_code_section_and_the_body_carry_their_padded_lengths() {
    let ops = simple();
    let members = [member_of(1, OWN, &ops), member_of(2, OTHER, &ops)];
    let mut limit = usize::MAX;
    let (result, buffer) = emitted(CAP_AVAILABLE | CAP_TABLE | CAP_SIMD, &members, &mut limit);
    let length = result.unwrap();
    let section = buffer.iter().position(|byte| *byte == 0x0a).unwrap();
    let read = |at: usize| {
        buffer[at..at + PADDED_LENGTH_BYTES]
            .iter()
            .enumerate()
            .fold(0_usize, |sum, (index, byte)| sum | (usize::from(*byte & 0x7f) << (7 * index)))
    };
    let section_size = read(section + 1);
    assert_eq!(section + 1 + PADDED_LENGTH_BYTES + section_size, length);
    let body_size = read(section + 1 + PADDED_LENGTH_BYTES + 1);
    assert_eq!(section + 1 + PADDED_LENGTH_BYTES + 1 + PADDED_LENGTH_BYTES + body_size, length);
}

#[test]
fn a_block_whose_first_op_is_not_supported_leaves_the_limit_and_the_buffer_alone() {
    let ops = std::vec![generic_with(0), filler(ADD)];
    let members = [member_of(1, OWN, &ops)];
    let mut limit = 9;
    let (result, buffer) = emitted(0, &members, &mut limit);
    assert_eq!(result, Err(ModuleError::Unsupported));
    assert_eq!(limit, 9);
    assert!(buffer.iter().all(|byte| *byte == 0xaa));
}

#[test]
fn the_limit_is_cut_to_the_translated_prefix_and_reported_back() {
    let ops = std::vec![filler(ADD), filler(LOAD), generic_with(0), filler(ADD)];
    let members = [member_of(1, OWN, &ops)];
    let mut limit = usize::MAX;
    let (result, _) = emitted(0, &members, &mut limit);
    assert!(result.is_ok());
    assert_eq!(limit, 2);
    let mut cut = 1;
    assert!(emitted(CAP_AVAILABLE | CAP_TABLE, &members, &mut cut).0.is_ok());
    assert_eq!(cut, 1);
}

#[test]
fn a_module_that_does_not_fit_reports_overflow_with_the_prefix_it_tried() {
    let mut ops: Vec<Op> = (0..crate::test_support::block::CASE_OPS as u64 - 1)
        .map(|index| Op { imm: index * UNSHAREABLE_STRIDE, ..filler(LOAD) })
        .collect();
    ops.push(jump(Kind::B, OTHER));
    let blocks: Vec<Member<'_>> = (0..crate::test_support::block::CASE_MEMBERS)
        .map(|slot| member_of(u32::try_from(slot).unwrap(), OWN + 0x1000 * slot as u64, &ops))
        .collect();
    let mut limit = usize::MAX;
    let (result, _) = emitted(CAP_SIMD, &blocks, &mut limit);
    assert_eq!(result, Err(ModuleError::Overflow));
    assert_eq!(limit, ops.len());
}

const RETURN_CALL_INDIRECT: [u8; 3] = [0x13, 0x00, 0x00];
const PRODUCTION: u32 = CAP_AVAILABLE | CAP_MEM32 | CAP_TABLE | CAP_SIMD;

fn bytes_of(caps: u32, members: &[Member<'_>]) -> Vec<u8> {
    let mut limit = usize::MAX;
    let (result, buffer) = emitted(caps, members, &mut limit);
    buffer[..result.unwrap()].to_vec()
}

fn tail_calls(bytes: &[u8]) -> bool {
    bytes.windows(RETURN_CALL_INDIRECT.len()).any(|window| window == RETURN_CALL_INDIRECT)
}

#[test]
fn chaining_needs_the_jit_the_table_and_the_tail_call_bit_together() {
    assert!(chaining(CAP_AVAILABLE | CAP_TABLE | CAP_TAIL));
    assert!(!chaining(CAP_TABLE | CAP_TAIL));
    assert!(!chaining(CAP_AVAILABLE | CAP_TAIL));
    assert!(!chaining(CAP_AVAILABLE | CAP_TABLE));
    assert!(!chaining(0));
}

#[test]
fn a_module_for_a_host_without_the_tail_bit_has_exactly_the_bytes_it_had_before_chaining_existed() {
    let ops = simple();
    let members = [member_of(1, OWN, &ops), member_of(2, OTHER, &ops)];
    assert!(!tail_calls(&bytes_of(PRODUCTION, &members)));
    for without in [CAP_TABLE, CAP_AVAILABLE] {
        let hosted = PRODUCTION & !without;
        assert_eq!(bytes_of(hosted | CAP_TAIL, &members), bytes_of(hosted, &members));
    }
}

#[test]
fn a_module_for_a_host_with_the_tail_bit_ends_each_done_exit_in_a_tail_call_through_the_table() {
    let ops = simple();
    let single = [member_of(1, OWN, &ops)];
    let region = [member_of(1, OWN, &ops), member_of(2, OTHER, &ops)];
    for members in [&single[..], &region[..]] {
        let plain = bytes_of(PRODUCTION, members);
        let chained = bytes_of(PRODUCTION | CAP_TAIL, members);
        assert!(tail_calls(&chained) && !tail_calls(&plain));
        assert!(chained.len() > plain.len());
    }
}

#[test]
fn a_module_that_chains_in_memory64_calls_the_table_with_a_64_bit_index() {
    let ops = simple();
    let members = [member_of(1, OWN, &ops)];
    let narrow = bytes_of(PRODUCTION | CAP_TAIL, &members);
    let wide = bytes_of((PRODUCTION | CAP_TAIL) & !CAP_MEM32, &members);
    assert!(tail_calls(&wide));
    assert_ne!(narrow, wide);
}

#[test]
fn only_a_single_block_module_refunds_its_side_exits_in_the_chain_and_only_an_open_one_counts_growth() {
    let ops = simple();
    let looping = std::vec![filler(ADD), jump(Kind::B, OWN)];
    let lone = member_of(1, OWN, &ops);
    let own_loop = member_of(1, OWN, &looping);
    let [first, second] = [member_of(1, OWN, &ops), member_of(2, OTHER, &ops)];
    let full: Vec<Member<'_>> = (0..u32::try_from(kwemu_mmu::types::REGION_MEMBERS).unwrap())
        .map(|index| member_of(index + 1, OWN + 0x1000 * u64::from(index), &ops))
        .collect();
    assert_eq!(
        chain_exit(&[lone], ops.len()),
        ChainExit { side_ninsn: Some(lone.block.ninsn.into()), can_grow: true }
    );
    assert_eq!(
        chain_exit(&[own_loop], looping.len()),
        ChainExit { side_ninsn: Some(own_loop.block.ninsn.into()), can_grow: false }
    );
    assert_eq!(chain_exit(&[first, second], ops.len()), ChainExit { side_ninsn: None, can_grow: true });
    assert_eq!(chain_exit(&full, ops.len()), ChainExit { side_ninsn: None, can_grow: false });
}
