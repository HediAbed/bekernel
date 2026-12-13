#![allow(clippy::unwrap_used)]

use kwemu_exec::testing::{FlatMemory, apply};
use kwemu_exec::{AtomicOperation, Memory, Size};
use kwemu_state::Access;

const BASE: u64 = 0x10_0000;
const PAGE: u64 = 4096;
const SECOND_PAGE: u64 = BASE + PAGE;
const READ_ONLY: u64 = BASE + 2 * PAGE;
const BEYOND: u64 = BASE + 3 * PAGE;

fn memory() -> FlatMemory {
    let mut memory = FlatMemory::new(BASE);
    memory.map(2, true).unwrap();
    memory.map(1, false).unwrap();
    memory
}

#[test]
fn every_size_round_trips_and_a_quad_keeps_the_halves_in_order() {
    let mut memory = memory();
    let value = 0x0123_4567_89ab_cdef_fedc_ba98_7654_3210_u128;
    for size in Size::ALL {
        memory.store(BASE + 64, size, value).unwrap();
        let mask = if size == Size::Quad { u128::MAX } else { (1_u128 << (size.bytes() * 8)) - 1 };
        assert_eq!(memory.load(BASE + 64, size).unwrap(), value & mask);
    }
    assert_eq!(memory.load(BASE + 64, Size::Double).unwrap(), 0xfedc_ba98_7654_3210);
    assert_eq!(memory.load(BASE + 72, Size::Double).unwrap(), 0x0123_4567_89ab_cdef);
}

#[test]
fn an_access_across_pages_is_one_access_and_a_fault_leaves_no_trace() {
    let mut memory = memory();
    memory.store(SECOND_PAGE - 8, Size::Quad, u128::MAX).unwrap();
    assert_eq!(memory.load(SECOND_PAGE - 8, Size::Quad).unwrap(), u128::MAX);
    let error = memory.store(READ_ONLY - 8, Size::Quad, 0).unwrap_err();
    assert_eq!(error.access, Access::Write);
    assert_eq!(memory.load(READ_ONLY - 8, Size::Double).unwrap(), 0);
    assert_eq!(memory.load(READ_ONLY - 8, Size::Quad).unwrap(), 0);
    assert!(memory.load(BEYOND - 8, Size::Quad).is_err());
    assert!(memory.probe(BEYOND, Access::Read).is_err());
    assert!(memory.probe(READ_ONLY, Access::Write).is_err());
    assert!(memory.probe(READ_ONLY, Access::Read).is_ok());
}

#[test]
fn read_modify_write_returns_the_old_value_and_stores_the_result() {
    let mut memory = memory();
    let cases = [
        (AtomicOperation::Add, 0xff_u64, 2_u64, 1_u64),
        (AtomicOperation::Clear, 0xff, 0x0f, 0xf0),
        (AtomicOperation::Xor, 0xff, 0x0f, 0xf0),
        (AtomicOperation::Set, 0xf0, 0x0f, 0xff),
        (AtomicOperation::SignedMax, 0x80, 0x7f, 0x7f),
        (AtomicOperation::SignedMin, 0x80, 0x7f, 0x80),
        (AtomicOperation::UnsignedMax, 0x80, 0x7f, 0x80),
        (AtomicOperation::UnsignedMin, 0x80, 0x7f, 0x7f),
        (AtomicOperation::Swap, 0x80, 0x7f, 0x7f),
    ];
    for (operation, old, operand, new) in cases {
        memory.store_atomic(BASE, Size::Byte, old).unwrap();
        assert_eq!(
            memory.read_modify_write(BASE, Size::Byte, operation, operand).unwrap(),
            old,
            "{operation:?}"
        );
        assert_eq!(memory.load_atomic(BASE, Size::Byte).unwrap(), new, "{operation:?}");
    }
}

#[test]
fn signed_comparisons_follow_the_access_size() {
    assert_eq!(apply(AtomicOperation::SignedMax, Size::Half, 0x8000, 1), 1);
    assert_eq!(apply(AtomicOperation::SignedMax, Size::Word, 0x8000_0000, 1), 1);
    assert_eq!(apply(AtomicOperation::SignedMax, Size::Double, 1 << 63, 1), 1);
    assert_eq!(apply(AtomicOperation::SignedMin, Size::Word, 0x8000_0000, 1), 0x8000_0000);
    assert_eq!(apply(AtomicOperation::Add, Size::Byte, 0xff, 1), 0);
}

#[test]
fn compare_exchange_stores_only_on_a_match_and_always_returns_the_old_value() {
    let mut memory = memory();
    memory.store_atomic(BASE, Size::Word, 0x1111_2222).unwrap();
    assert_eq!(memory.compare_exchange(BASE, Size::Word, 0x1111_2223, 5).unwrap(), 0x1111_2222);
    assert_eq!(memory.load_atomic(BASE, Size::Word).unwrap(), 0x1111_2222);
    assert_eq!(memory.compare_exchange(BASE, Size::Word, 0x1111_2222, 5).unwrap(), 0x1111_2222);
    assert_eq!(memory.load_atomic(BASE, Size::Word).unwrap(), 5);
    assert!(memory.compare_exchange(READ_ONLY, Size::Word, 0, 1).is_err());
}

#[test]
fn compare_exchange_pair_swaps_both_halves_or_neither() {
    let mut memory = memory();
    memory.store(BASE + 16, Size::Quad, (2_u128 << 64) | 1).unwrap();
    assert_eq!(memory.compare_exchange_pair(BASE + 16, (1, 3), (7, 8)).unwrap(), (1, 2));
    assert_eq!(memory.load(BASE + 16, Size::Quad).unwrap(), (2_u128 << 64) | 1);
    assert_eq!(memory.compare_exchange_pair(BASE + 16, (1, 2), (7, 8)).unwrap(), (1, 2));
    assert_eq!(memory.load(BASE + 16, Size::Quad).unwrap(), (8_u128 << 64) | 7);
    assert!(memory.compare_exchange_pair(READ_ONLY, (0, 0), (1, 1)).is_err());
}
