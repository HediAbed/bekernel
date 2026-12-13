#![expect(clippy::inline_always)]

use kwemu_mmu::Scalar;
use kwemu_state::arith::{self, op2};

use crate::fields::{
    FIELD_A, FIELD_B, FIELD_C, FIELD_D, FIELD_E, FIELD_F, FIELD_G, NARROW_FORM_FLAG, WIDE_FORM_SHIFT, all,
    amount, any_slot, byte, count, general, half_index, next_half_index, set_general,
};
use crate::guest::Guest;
use crate::memory::{PAIR_LANES, QUAD_PAIR_LANES, faulted, load, load_pair, store, store_many, stored};
use crate::pass::{Cx, Next};

const QUAD_BYTES: u64 = 16;
const EXTENSION_SHIFT: u32 = FIELD_G * 8 - WIDE_FORM_SHIFT;
const ADDRESS_IMMEDIATE: u64 = 0;
const ADDRESS_INDEXED: u64 = 1;
const VECTOR_BYTE: u32 = 0;
const VECTOR_HALF: u32 = 1;
const VECTOR_WORD: u32 = 2;

#[inline(always)]
const fn extend(value: u64, w: u64) -> u64 {
    arith::load_extend(value, count(w, FIELD_D), (w >> EXTENSION_SHIFT) & NARROW_FORM_FLAG != 0)
}

#[inline(always)]
const fn loaded<T: Scalar>(value: u64, w: u64) -> u64 {
    if T::BYTES == size_of::<u64>() { value } else { extend(value, w) }
}

#[inline(always)]
const fn indexed_address(base: u64, w: u64, imm: u64) -> u64 {
    base.wrapping_add(imm & all(byte(w, FIELD_F)))
}

#[inline(always)]
const fn register_address(base: u64, offset: u64, w: u64, imm: u64) -> u64 {
    base.wrapping_add(op2(offset, count(w, FIELD_E), count(w, FIELD_F), imm))
}

#[inline(always)]
pub fn ldr_i<T: Scalar, G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let va = general(cx.regs.slots(), w, FIELD_B).wrapping_add(imm);
    let Some(value) = load::<T, G>(cx, va) else { return Next::Fault };
    set_general(cx.regs.slots(), w, FIELD_A, loaded::<T>(value, w));
    Next::Cont
}

#[inline(always)]
pub fn ldr_w<T: Scalar, G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let base = general(cx.regs.slots(), w, FIELD_B);
    let Some(value) = load::<T, G>(cx, indexed_address(base, w, imm)) else { return Next::Fault };
    let s = cx.regs.slots();
    set_general(s, w, FIELD_B, base.wrapping_add(imm));
    set_general(s, w, FIELD_A, loaded::<T>(value, w));
    Next::Cont
}

#[inline(always)]
pub fn ldr_r<T: Scalar, G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let s = cx.regs.slots();
    let va = register_address(general(s, w, FIELD_B), general(s, w, FIELD_C), w, imm);
    let Some(value) = load::<T, G>(cx, va) else { return Next::Fault };
    set_general(cx.regs.slots(), w, FIELD_A, loaded::<T>(value, w));
    Next::Cont
}

#[inline(always)]
pub fn str_i<T: Scalar, G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let s = cx.regs.slots();
    let va = general(s, w, FIELD_B).wrapping_add(imm);
    let data = any_slot(s, w, FIELD_A);
    stored(store::<T, G>(cx, va, data))
}

#[inline(always)]
pub fn str_w<T: Scalar, G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let s = cx.regs.slots();
    let base = general(s, w, FIELD_B);
    let data = any_slot(s, w, FIELD_A);
    let status = store::<T, G>(cx, indexed_address(base, w, imm), data);
    if faulted(status) {
        return Next::Fault;
    }
    set_general(cx.regs.slots(), w, FIELD_B, base.wrapping_add(imm));
    stored(status)
}

#[inline(always)]
pub fn str_r<T: Scalar, G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let s = cx.regs.slots();
    let va = register_address(general(s, w, FIELD_B), general(s, w, FIELD_C), w, imm);
    let data = any_slot(s, w, FIELD_A);
    stored(store::<T, G>(cx, va, data))
}

#[inline(always)]
const fn pair_address(base: u64, w: u64, imm: u64, writeback: bool) -> u64 {
    if writeback { base.wrapping_add(imm & all(byte(w, FIELD_E))) } else { base.wrapping_add(imm) }
}

#[inline(always)]
const fn pair_loaded<T: Scalar>(value: u64, w: u64) -> u64 {
    if T::BYTES == size_of::<u64>() {
        return value;
    }
    let sign_shift = count(w, FIELD_D);
    value.wrapping_shl(sign_shift).cast_signed().wrapping_shr(sign_shift).cast_unsigned()
}

#[inline(always)]
pub fn ldp<T: Scalar, G: Guest, const WRITEBACK: bool>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let base = general(cx.regs.slots(), w, FIELD_B);
    let Some(pair) = load_pair::<T, G>(cx, pair_address(base, w, imm, WRITEBACK)) else { return Next::Fault };
    let s = cx.regs.slots();
    if WRITEBACK {
        set_general(s, w, FIELD_B, base.wrapping_add(imm));
    }
    set_general(s, w, FIELD_A, pair_loaded::<T>(pair.first, w));
    set_general(s, w, FIELD_C, pair_loaded::<T>(pair.second, w));
    Next::Cont
}

#[inline(always)]
pub fn stp<T: Scalar, G: Guest, const WRITEBACK: bool>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let s = cx.regs.slots();
    let base = general(s, w, FIELD_B);
    let values = [any_slot(s, w, FIELD_A), any_slot(s, w, FIELD_C)];
    let status = store_many::<T, G, PAIR_LANES>(cx, pair_address(base, w, imm, WRITEBACK), values);
    if faulted(status) {
        return Next::Fault;
    }
    if WRITEBACK {
        set_general(cx.regs.slots(), w, FIELD_B, base.wrapping_add(imm));
    }
    stored(status)
}

#[inline(never)]
pub fn ldr_v<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let s = cx.regs.slots();
    let base = general(s, w, FIELD_B);
    let mode = byte(w, FIELD_E);
    let va = match mode {
        ADDRESS_IMMEDIATE => base.wrapping_add(imm),
        ADDRESS_INDEXED => indexed_address(base, w, imm),
        _ => base.wrapping_add(op2(general(s, w, FIELD_C), count(w, FIELD_F), count(w, FIELD_G), imm)),
    };
    let loaded = match amount(w, FIELD_D) {
        VECTOR_BYTE => load::<u8, G>(cx, va),
        VECTOR_HALF => load::<u16, G>(cx, va),
        VECTOR_WORD => load::<u32, G>(cx, va),
        _ => load::<u64, G>(cx, va),
    };
    let Some(value) = loaded else { return Next::Fault };
    let s = cx.regs.slots();
    if mode == ADDRESS_INDEXED {
        set_general(s, w, FIELD_B, base.wrapping_add(imm));
    }
    s[half_index(w, FIELD_A)] = value;
    s[next_half_index(w, FIELD_A)] = 0;
    Next::Cont
}

#[inline(always)]
pub fn ldr_q<G: Guest, const KIND: u8>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let s = cx.regs.slots();
    let base = general(s, w, FIELD_B);
    let va = quad_address::<KIND>(s, base, w, imm);
    let Some(pair) = load_pair::<u64, G>(cx, va) else { return Next::Fault };
    let s = cx.regs.slots();
    if KIND == QUAD_INDEXED {
        set_general(s, w, FIELD_B, base.wrapping_add(imm));
    }
    s[half_index(w, FIELD_A)] = pair.first;
    s[next_half_index(w, FIELD_A)] = pair.second;
    Next::Cont
}

pub const QUAD_IMMEDIATE: u8 = 0;
pub const QUAD_INDEXED: u8 = 1;
pub const QUAD_REGISTER: u8 = 2;

#[inline(always)]
fn quad_address<const KIND: u8>(s: &crate::fields::Slots, base: u64, w: u64, imm: u64) -> u64 {
    match KIND {
        QUAD_IMMEDIATE => base.wrapping_add(imm),
        QUAD_INDEXED => indexed_address(base, w, imm),
        _ => register_address(base, general(s, w, FIELD_C), w, imm),
    }
}

#[inline(always)]
pub fn str_q<G: Guest, const KIND: u8>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let s = cx.regs.slots();
    let base = general(s, w, FIELD_B);
    let va = quad_address::<KIND>(s, base, w, imm);
    let values = [s[half_index(w, FIELD_A)], s[next_half_index(w, FIELD_A)]];
    let status = store_many::<u64, G, PAIR_LANES>(cx, va, values);
    if faulted(status) {
        return Next::Fault;
    }
    if KIND == QUAD_INDEXED {
        set_general(cx.regs.slots(), w, FIELD_B, base.wrapping_add(imm));
    }
    stored(status)
}

#[inline(always)]
pub fn ldp_q<G: Guest, const WRITEBACK: bool>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let base = general(cx.regs.slots(), w, FIELD_B);
    let va = pair_address(base, w, imm, WRITEBACK);
    let Some(low) = load_pair::<u64, G>(cx, va) else { return Next::Fault };
    let Some(high) = load_pair::<u64, G>(cx, va.wrapping_add(QUAD_BYTES)) else { return Next::Fault };
    let s = cx.regs.slots();
    if WRITEBACK {
        set_general(s, w, FIELD_B, base.wrapping_add(imm));
    }
    s[half_index(w, FIELD_A)] = low.first;
    s[next_half_index(w, FIELD_A)] = low.second;
    s[half_index(w, FIELD_C)] = high.first;
    s[next_half_index(w, FIELD_C)] = high.second;
    Next::Cont
}

#[inline(always)]
pub fn stp_q<G: Guest, const WRITEBACK: bool>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let s = cx.regs.slots();
    let base = general(s, w, FIELD_B);
    let values = [
        s[half_index(w, FIELD_A)],
        s[next_half_index(w, FIELD_A)],
        s[half_index(w, FIELD_C)],
        s[next_half_index(w, FIELD_C)],
    ];
    let status = store_many::<u64, G, QUAD_PAIR_LANES>(cx, pair_address(base, w, imm, WRITEBACK), values);
    if faulted(status) {
        return Next::Fault;
    }
    if WRITEBACK {
        set_general(cx.regs.slots(), w, FIELD_B, base.wrapping_add(imm));
    }
    stored(status)
}
