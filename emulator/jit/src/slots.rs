use kwemu_state::abi::SLOT_BYTES;
use kwemu_state::frame::{FIRST_VECTOR_SLOT, NZCV_SLOT, TPIDR_SLOT, ZR_SLOT};

use crate::emit::Emit;
use crate::locals::{L_NZCV, L_TPIDR, L_VBASE, L_VTMP, L_X, L_XBASE, V_HALVES};
use crate::simd::{I64X2_EXTRACT_LANE, I64X2_REPLACE_LANE, I64X2_SPLAT, V128_LOAD, V128_STORE};
use crate::wasm::{DROP, I64_LOAD, I64_STORE};

const HALVES_PER_VECTOR: u8 = 2;
const LOW_HALF_LANE_MASK: u8 = 1;
const HIGH_LANE: u8 = 1;
pub const QWORD_ALIGNMENT: u8 = 3;
const SLOT_BYTE_SIZE: u64 = SLOT_BYTES as u64;

#[must_use]
pub fn off(slot: u8) -> u64 {
    u64::from(slot) * SLOT_BYTE_SIZE
}

#[must_use]
pub fn is_vector_half(slot: u8) -> bool {
    slot >= FIRST_VECTOR_SLOT && u32::from(slot) < u32::from(FIRST_VECTOR_SLOT) + V_HALVES
}

#[must_use]
pub fn vector_register(slot: u8) -> u8 {
    slot.wrapping_sub(FIRST_VECTOR_SLOT) / HALVES_PER_VECTOR
}

fn half_lane(slot: u8) -> u8 {
    slot.wrapping_sub(FIRST_VECTOR_SLOT) & LOW_HALF_LANE_MASK
}

fn low_slot(register: u8) -> u8 {
    FIRST_VECTOR_SLOT.wrapping_add(HALVES_PER_VECTOR.wrapping_mul(register))
}

#[must_use]
pub fn vloc(register: u8) -> u32 {
    L_VBASE + u32::from(register)
}

#[must_use]
pub fn local(slot: u8) -> u32 {
    if slot < ZR_SLOT {
        L_XBASE + u32::from(slot)
    } else if slot == TPIDR_SLOT {
        L_TPIDR
    } else if slot == NZCV_SLOT {
        L_NZCV
    } else {
        L_VBASE + u32::from(slot.wrapping_sub(FIRST_VECTOR_SLOT))
    }
}

pub fn get(e: &mut Emit<'_>, slot: u8) {
    if e.simd && is_vector_half(slot) {
        e.get(vloc(vector_register(slot)));
        e.vlane(I64X2_EXTRACT_LANE, half_lane(slot));
    } else if slot == ZR_SLOT {
        e.k64(0);
    } else {
        e.get(local(slot));
    }
}

pub fn set(e: &mut Emit<'_>, slot: u8) {
    if e.simd && is_vector_half(slot) {
        let vector = vloc(vector_register(slot));
        e.set(L_VTMP);
        e.get(vector);
        e.get(L_VTMP);
        e.vlane(I64X2_REPLACE_LANE, half_lane(slot));
        e.set(vector);
    } else if slot == ZR_SLOT {
        e.op(DROP);
    } else {
        e.set(local(slot));
    }
}

pub fn set_scalar(e: &mut Emit<'_>, lo: u8) {
    if e.simd {
        e.vop(I64X2_SPLAT);
        e.k64(0);
        e.vlane(I64X2_REPLACE_LANE, HIGH_LANE);
        e.set(vloc(vector_register(lo)));
    } else {
        e.set(local(lo));
        e.k64(0);
        e.set(local(lo.wrapping_add(1)));
    }
}

pub fn get_v(e: &mut Emit<'_>, register: u8) {
    e.get(vloc(register));
}

pub fn set_v(e: &mut Emit<'_>, register: u8) {
    e.set(vloc(register));
}

pub fn set_v64(e: &mut Emit<'_>, register: u8) {
    e.k64(0);
    e.vlane(I64X2_REPLACE_LANE, HIGH_LANE);
    e.set(vloc(register));
}

pub fn set_vq(e: &mut Emit<'_>, register: u8, q: bool) {
    if q {
        set_v(e, register);
    } else {
        set_v64(e, register);
    }
}

pub fn load_v(e: &mut Emit<'_>, register: u8) {
    let lo = low_slot(register);
    if e.simd {
        e.get(L_X);
        e.addr();
        e.vop(V128_LOAD);
        e.uleb(u64::from(QWORD_ALIGNMENT));
        e.uleb(off(lo));
        e.set(vloc(register));
        return;
    }
    for half in 0..HALVES_PER_VECTOR {
        let slot = lo.wrapping_add(half);
        e.get(L_X);
        e.addr();
        e.mem(I64_LOAD, QWORD_ALIGNMENT, off(slot));
        e.set(local(slot));
    }
}

pub fn store_v(e: &mut Emit<'_>, register: u8) {
    let lo = low_slot(register);
    if e.simd {
        e.get(L_X);
        e.addr();
        e.get(vloc(register));
        e.vop(V128_STORE);
        e.uleb(u64::from(QWORD_ALIGNMENT));
        e.uleb(off(lo));
        return;
    }
    for half in 0..HALVES_PER_VECTOR {
        let slot = lo.wrapping_add(half);
        e.get(L_X);
        e.addr();
        e.get(local(slot));
        e.mem(I64_STORE, QWORD_ALIGNMENT, off(slot));
    }
}
