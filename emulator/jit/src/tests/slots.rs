use std::vec;

use super::with_emit;
use crate::emit::Emit;
use crate::locals::{L_NZCV, L_TPIDR, L_VBASE, L_W, L_XBASE, V_HALVES};
use crate::slots::{self, is_vector_half, local, vector_register, vloc};
use crate::usage::{Use, abc, rd, vbit, wr, xbit};
use kwemu_decode::{Kind, Op};
use kwemu_state::frame::{FIRST_VECTOR_SLOT, NZCV_SLOT, SP_SLOT, TPIDR_SLOT, ZR_SLOT};

fn simd(body: impl FnOnce(&mut Emit<'_>)) -> vec::Vec<u8> {
    with_emit(false, |e| {
        e.simd = true;
        body(e);
    })
    .0
}

#[test]
fn every_slot_class_has_its_own_local() {
    assert_eq!(local(0), L_XBASE);
    assert_eq!(local(SP_SLOT), L_XBASE + 31);
    assert_eq!(local(TPIDR_SLOT), L_TPIDR);
    assert_eq!(local(NZCV_SLOT), L_NZCV);
    assert_eq!(local(FIRST_VECTOR_SLOT), L_VBASE);
    assert_eq!(vloc(vector_register(FIRST_VECTOR_SLOT + 3)), L_VBASE + 1);
}

#[test]
fn the_zero_register_reads_as_a_constant_and_drops_writes() {
    assert_eq!(with_emit(false, |e| slots::get(e, ZR_SLOT)).0, vec![0x42, 0x00]);
    assert_eq!(with_emit(false, |e| slots::set(e, ZR_SLOT)).0, vec![0x1a]);
}

#[test]
fn a_vector_half_is_a_lane_of_a_v128_local_with_simd() {
    let high = FIRST_VECTOR_SLOT + 1;
    assert!(is_vector_half(high));
    assert_eq!(simd(|e| slots::get(e, high)), vec![0x20, 0x4f, 0xfd, 0x1d, 0x01]);
    assert_eq!(
        simd(|e| slots::set(e, high)),
        vec![0x21, 0x46, 0x20, 0x4f, 0x20, 0x46, 0xfd, 0x1e, 0x01, 0x21, 0x4f]
    );
}

#[test]
fn a_scalar_result_zeroes_the_high_half_in_both_forms() {
    let with_simd = simd(|e| slots::set_scalar(e, FIRST_VECTOR_SLOT));
    assert_eq!(with_simd, vec![0xfd, 0x12, 0x42, 0x00, 0xfd, 0x1e, 0x01, 0x21, 0x4f]);
    let plain = with_emit(false, |e| slots::set_scalar(e, FIRST_VECTOR_SLOT)).0;
    assert_eq!(plain, vec![0x21, 0x4f, 0x42, 0x00, 0x21, 0x50]);
}

#[test]
fn a_vector_loads_as_one_v128_or_two_halves() {
    let wide = simd(|e| slots::load_v(e, 1));
    assert_eq!(wide, vec![0x20, 0x00, 0xfd, 0x00, 0x03, 0xb0, 0x02, 0x21, 0x50]);
    let halves = with_emit(true, |e| slots::load_v(e, 1)).0;
    assert_eq!(
        halves,
        vec![
            0x20, 0x00, 0xa7, 0x29, 0x03, 0xb0, 0x02, 0x21, 0x51, 0x20, 0x00, 0xa7, 0x29, 0x03, 0xb8, 0x02,
            0x21, 0x52
        ]
    );
}

#[test]
fn use_bits_follow_the_slot_class() {
    assert_eq!(xbit(5), 1 << 5);
    assert_eq!(xbit(ZR_SLOT), 0);
    assert_eq!(vbit(FIRST_VECTOR_SLOT + 5), 1 << 2);
    assert_eq!(vbit(0), 0);
    assert!(rd(NZCV_SLOT).flags_read);
    assert!(wr(TPIDR_SLOT).tpidr_write);
    assert_eq!(rd(ZR_SLOT), Use::default());
}

#[test]
fn the_common_op_shape_reads_b_and_c_and_writes_a() {
    let op = Op { kind: Kind::Nop, a: 3, b: 4, c: FIRST_VECTOR_SLOT, d: 0, e: 0, f: 0, g: 0, imm: 0 };
    let usage = abc(&op);
    assert_eq!((usage.read, usage.write, usage.vread), (1 << 4, 1 << 3, 1));
    assert!(usage.with(Use { flags_write: true, ..Use::default() }).flags_write);
}

const HALVES_PER_VECTOR: u8 = 2;

#[test]
fn with_simd_no_slot_access_reaches_the_i32_local_group() {
    drop(simd(|e| {
        let slot_count = FIRST_VECTOR_SLOT + u8::try_from(V_HALVES).unwrap_or_default();
        let real =
            |slot: u8| slot <= ZR_SLOT || slot == NZCV_SLOT || slot == TPIDR_SLOT || is_vector_half(slot);
        for slot in (0..slot_count).filter(|slot| real(*slot)) {
            slots::get(e, slot);
            slots::set(e, slot);
        }
        for register in 0..u8::try_from(crate::locals::V_REGISTERS).unwrap_or_default() {
            slots::load_v(e, register);
            slots::store_v(e, register);
            slots::get_v(e, register);
            slots::set_v(e, register);
            slots::set_scalar(e, FIRST_VECTOR_SLOT + register * HALVES_PER_VECTOR);
        }
        assert!(e.top < L_W);
    }));
}
