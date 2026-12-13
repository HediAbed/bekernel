use std::vec;
use std::vec::Vec;

use kwemu_mmu::types::MODULE_BUFFER_BYTES;

use super::with_emit;
use crate::emit::Emit;
use crate::wasm::{BR, END, F64_CONST, I32_LOAD, LOOP};

fn addr(e: &mut Emit<'_>) {
    e.addr();
}

fn irq_word(e: &mut Emit<'_>) {
    e.irq_word();
}

fn uleb(value: u64) -> Vec<u8> {
    with_emit(false, |e| e.uleb(value)).0
}

fn sleb(value: i64) -> Vec<u8> {
    with_emit(false, |e| e.sleb(value)).0
}

#[test]
fn unsigned_leb_changes_length_at_every_seven_bit_boundary() {
    assert_eq!(uleb(0), vec![0x00]);
    assert_eq!(uleb(127), vec![0x7f]);
    assert_eq!(uleb(128), vec![0x80, 0x01]);
    assert_eq!(uleb(16_383), vec![0xff, 0x7f]);
    assert_eq!(uleb(16_384), vec![0x80, 0x80, 0x01]);
    assert_eq!(uleb(624_485), vec![0xe5, 0x8e, 0x26]);
    assert_eq!(uleb(1 << 21).len(), 4);
    assert_eq!(uleb(1 << 28).len(), 5);
    assert_eq!(uleb(1 << 35).len(), 6);
    assert_eq!(uleb(1 << 63).len(), 10);
    assert_eq!(uleb(u64::MAX), vec![0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01]);
}

#[test]
fn signed_leb_stops_on_the_sign_bit() {
    assert_eq!(sleb(0), vec![0x00]);
    assert_eq!(sleb(63), vec![0x3f]);
    assert_eq!(sleb(64), vec![0xc0, 0x00]);
    assert_eq!(sleb(-64), vec![0x40]);
    assert_eq!(sleb(-65), vec![0xbf, 0x7f]);
    assert_eq!(sleb(-123_456), vec![0xc0, 0xbb, 0x78]);
    assert_eq!(sleb(-8192), vec![0x80, 0x40]);
    assert_eq!(sleb(-8193), vec![0xff, 0xbf, 0x7f]);
    assert_eq!(sleb(i64::MIN), vec![0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x7f]);
    assert_eq!(sleb(i64::MAX), vec![0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00]);
}

#[test]
fn constants_are_signed_leb_after_their_opcode() {
    assert_eq!(with_emit(false, |e| e.k64(u64::MAX)).0, vec![0x42, 0x7f]);
    assert_eq!(with_emit(false, |e| e.k32(-1)).0, vec![0x41, 0x7f]);
    assert_eq!(with_emit(false, |e| e.k32(i32::MIN)).0, vec![0x41, 0x80, 0x80, 0x80, 0x80, 0x78]);
}

#[test]
fn float_constants_are_eight_little_endian_bytes() {
    let bytes = with_emit(false, |e| e.kf(1.0)).0;
    assert_eq!(bytes, vec![F64_CONST, 0, 0, 0, 0, 0, 0, 0xf0, 0x3f]);
}

#[test]
fn the_highest_touched_local_is_tracked() {
    let mut buffer = super::fresh();
    let mut emit = Emit::new(&mut buffer, false);
    emit.get(5);
    emit.set(200);
    emit.tee(7);
    assert_eq!(emit.top, 200);
}

#[test]
fn addresses_are_wrapped_only_with_a_32_bit_memory() {
    assert_eq!(with_emit(false, addr).0, vec![]);
    assert_eq!(with_emit(true, addr).0, vec![0xa7]);
}

#[test]
fn the_interrupt_word_is_loaded_atomically_only_when_memory_is_shared() {
    let plain = with_emit(false, irq_word).0;
    assert_eq!(plain, vec![0x20, 0x02, I32_LOAD, 0x02, 0x00]);
    let shared = with_emit(true, |e| {
        e.shared = true;
        e.irq_word();
    })
    .0;
    assert_eq!(shared, vec![0x20, 0x02, 0xa7, 0xfe, 0x10, 0x02, 0x00]);
}

#[test]
fn nesting_counts_opens_and_the_exit_branch_targets_the_outermost() {
    let bytes = with_emit(false, |e| {
        e.open(LOOP, 0x40);
        e.open(LOOP, 0x40);
        e.br_exit();
        e.close();
        e.close();
    })
    .0;
    assert_eq!(bytes, vec![LOOP, 0x40, LOOP, 0x40, BR, 0x01, END, END]);
}

#[test]
fn a_table_call_pushes_the_index_in_the_width_of_the_memory() {
    assert_eq!(with_emit(true, |e| e.call_table(300)).0, vec![0x41, 0xac, 0x02, 0x11, 0x00, 0x00]);
    assert_eq!(with_emit(false, |e| e.call_table(300)).0, vec![0x42, 0xac, 0x02, 0x11, 0x00, 0x00]);
    let (bytes, ok) = with_emit(true, |e| e.call_table(u64::from(u32::MAX)));
    assert!(!ok);
    assert_eq!(bytes, vec![]);
}

#[test]
fn the_buffer_fills_to_the_last_byte_and_the_next_byte_overflows() {
    let mut buffer = super::fresh();
    let mut emit = Emit::new(&mut buffer, false);
    for _ in 0..MODULE_BUFFER_BYTES {
        emit.op(1);
    }
    assert!(emit.ok);
    assert_eq!(emit.pos, MODULE_BUFFER_BYTES);
    emit.op(1);
    assert!(!emit.ok);
    assert_eq!(emit.pos, MODULE_BUFFER_BYTES);
}

#[test]
fn a_multi_byte_value_at_the_end_writes_what_fits_and_flags_overflow() {
    let mut buffer = super::fresh();
    let mut emit = Emit::new(&mut buffer, false);
    emit.pos = MODULE_BUFFER_BYTES - 1;
    emit.uleb(300);
    assert!(!emit.ok);
    assert_eq!(emit.pos, MODULE_BUFFER_BYTES);
    assert_eq!(buffer[MODULE_BUFFER_BYTES - 1], 0xac);
}

#[test]
fn a_patched_placeholder_holds_the_length_of_what_follows_it() {
    let mut buffer = super::fresh();
    let mut emit = Emit::new(&mut buffer, false);
    emit.op(0xaa);
    let at = emit.reserve();
    for _ in 0..300 {
        emit.op(0x01);
    }
    emit.patch(at);
    assert_eq!(&buffer[at..at + 5], &[0xac, 0x82, 0x80, 0x80, 0x00]);
    assert_eq!(buffer[at + 5], 0x01);
    assert_eq!(buffer[at - 1], 0xaa);
}

#[test]
fn patching_after_an_overflow_changes_nothing() {
    let mut buffer = super::fresh();
    let mut emit = Emit::new(&mut buffer, false);
    let at = emit.reserve();
    emit.pos = MODULE_BUFFER_BYTES;
    emit.op(1);
    emit.patch(at);
    assert_eq!(&buffer[at..at + 5], &[0x80, 0x80, 0x80, 0x80, 0x00]);
}

#[test]
fn patching_a_position_past_the_end_does_nothing() {
    let mut buffer = super::fresh();
    let mut emit = Emit::new(&mut buffer, false);
    emit.op(1);
    emit.patch(MODULE_BUFFER_BYTES);
    assert_eq!(emit.pos, 1);
}

#[test]
fn a_long_span_sets_the_third_length_byte() {
    let mut buffer = super::fresh();
    let mut emit = Emit::new(&mut buffer, false);
    let at = emit.reserve();
    for _ in 0..20_000 {
        emit.op(1);
    }
    emit.patch(at);
    assert_eq!(&buffer[at..at + 5], &[0xa0, 0x9c, 0x81, 0x80, 0x00]);
}
