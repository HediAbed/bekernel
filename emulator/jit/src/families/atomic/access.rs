use super::layout::{L_HOST, SHARED_MEMORY, ZERO_BLOCK_BYTES, ZERO_STORE_BYTES};
use super::{A, Width, zero_for_stack};
use crate::emit::Emit;
use crate::locals::{L_CPU, L_VA};
use crate::offsets::{TLB_R_OFF, TLB_W_OFF};
use crate::slots::{self, QWORD_ALIGNMENT};
use crate::usage::At;
use crate::wasm::{I32_EQZ, I64_AND, I64_EQZ, I64_EXT_U, I64_STORE, IF, VOID_T};

pub(super) fn address(e: &mut Emit<'_>, a: &A, at: &At<'_>, write: bool) {
    let bytes = a.size.bytes();
    slots::get(e, a.n);
    e.set(L_VA);
    if bytes > 1 {
        e.get(L_VA);
        e.k64(bytes - 1);
        e.op(I64_AND);
        e.op(I64_EQZ);
        e.op(I32_EQZ);
        e.open(IF, VOID_T);
        e.hand_back(at.k, at.pc);
        e.close();
    }
    e.tlb_check(at.k, at.pc, if write { TLB_W_OFF } else { TLB_R_OFF }, bytes);
    if e.mem32 {
        e.op(I64_EXT_U);
    }
    e.set(L_HOST);
}

pub(super) fn host(e: &mut Emit<'_>) {
    e.get(L_HOST);
    e.addr();
}

pub(super) fn cpu_address(e: &mut Emit<'_>) {
    e.get(L_CPU);
    e.addr();
}

pub(super) fn atomic_access(e: &mut Emit<'_>, code: u8, size: Width) {
    e.atomic(code, size.log2(), 0);
}

pub(super) fn load(e: &mut Emit<'_>, size: Width) {
    let codes = size.codes();
    if SHARED_MEMORY {
        atomic_access(e, codes.load, size);
    } else {
        e.mem(codes.plain_load, size.log2(), 0);
    }
}

pub(super) fn store(e: &mut Emit<'_>, size: Width) {
    let codes = size.codes();
    if SHARED_MEMORY {
        atomic_access(e, codes.store, size);
    } else {
        e.mem(codes.plain_store, size.log2(), 0);
    }
}

pub(super) fn load_acquire(e: &mut Emit<'_>, a: &A, at: &At<'_>) {
    address(e, a, at, false);
    host(e);
    load(e, a.size);
    slots::set(e, zero_for_stack(a.t));
}

pub(super) fn store_release(e: &mut Emit<'_>, a: &A, at: &At<'_>) {
    address(e, a, at, true);
    host(e);
    slots::get(e, zero_for_stack(a.t));
    store(e, a.size);
}

pub(super) fn zero_block(e: &mut Emit<'_>, a: &A, at: &At<'_>) {
    slots::get(e, zero_for_stack(a.t));
    e.k64(!(ZERO_BLOCK_BYTES - 1));
    e.op(I64_AND);
    e.set(L_VA);
    e.tlb_check(at.k, at.pc, TLB_W_OFF, ZERO_BLOCK_BYTES);
    if e.mem32 {
        e.op(I64_EXT_U);
    }
    e.set(L_HOST);
    let mut offset = 0;
    while offset < ZERO_BLOCK_BYTES {
        host(e);
        e.k64(0);
        e.mem(I64_STORE, QWORD_ALIGNMENT, offset);
        offset += ZERO_STORE_BYTES;
    }
}
