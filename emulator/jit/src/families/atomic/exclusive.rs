use super::access::{address, atomic_access, cpu_address, host, load, store};
use super::layout::{
    EXCLUSIVE_SIZE_OFF, EXCLUSIVE_VALUE2_OFF, FENCE_OFF, I32_ATOMIC_RMW_ADD, L_COMPARE, L_OLD, L_V,
    NO_MONITOR, RESERVATION_OFF, RESERVATION_VALUE_OFF, SHARED_MEMORY,
};
use super::{A, zero_for_stack};
use crate::emit::{Emit, WORD_ALIGNMENT};
use crate::locals::L_VA;
use crate::slots::{self, QWORD_ALIGNMENT};
use crate::usage::At;
use crate::wasm::{
    DROP, ELSE, I32_AND, I32_EQ, I32_LOAD, I32_STORE, I64_AND, I64_EQ, I64_EXT_U, I64_LOAD, I64_STORE, I64_T,
    I64_XOR, IF,
};

pub(super) fn barrier(e: &mut Emit<'_>) {
    if !SHARED_MEMORY {
        return;
    }
    cpu_address(e);
    e.k32(0);
    e.atomic(I32_ATOMIC_RMW_ADD, WORD_ALIGNMENT, FENCE_OFF);
    e.op(DROP);
}

pub(super) fn close_monitor(e: &mut Emit<'_>) {
    cpu_address(e);
    e.k64(NO_MONITOR);
    e.mem(I64_STORE, QWORD_ALIGNMENT, RESERVATION_OFF);
}

fn open_monitor(e: &mut Emit<'_>, a: &A) {
    cpu_address(e);
    e.get(L_VA);
    e.mem(I64_STORE, QWORD_ALIGNMENT, RESERVATION_OFF);
    cpu_address(e);
    e.get(L_OLD);
    e.mem(I64_STORE, QWORD_ALIGNMENT, RESERVATION_VALUE_OFF);
    cpu_address(e);
    e.k32(a.size.bytes32());
    e.mem(I32_STORE, WORD_ALIGNMENT, EXCLUSIVE_SIZE_OFF);
    cpu_address(e);
    e.k64(0);
    e.mem(I64_STORE, QWORD_ALIGNMENT, EXCLUSIVE_VALUE2_OFF);
}

pub(super) fn load_exclusive(e: &mut Emit<'_>, a: &A, at: &At<'_>) {
    address(e, a, at, false);
    host(e);
    load(e, a.size);
    e.set(L_OLD);
    open_monitor(e, a);
    e.get(L_OLD);
    slots::set(e, zero_for_stack(a.t));
}

fn monitor_holds(e: &mut Emit<'_>, a: &A) {
    cpu_address(e);
    e.mem(I64_LOAD, QWORD_ALIGNMENT, RESERVATION_OFF);
    e.get(L_VA);
    e.op(I64_EQ);
    cpu_address(e);
    e.mem(I32_LOAD, WORD_ALIGNMENT, EXCLUSIVE_SIZE_OFF);
    e.k32(a.size.bytes32());
    e.op(I32_EQ);
    e.op(I32_AND);
}

fn shared_store(e: &mut Emit<'_>, a: &A) {
    host(e);
    cpu_address(e);
    e.mem(I64_LOAD, QWORD_ALIGNMENT, RESERVATION_VALUE_OFF);
    if a.size.mask() != u64::MAX {
        e.k64(a.size.mask());
        e.op(I64_AND);
    }
    e.tee(L_COMPARE);
    e.get(L_V);
    atomic_access(e, a.size.codes().compare_exchange, a.size);
    e.get(L_COMPARE);
    e.op(I64_EQ);
    e.op(I64_EXT_U);
}

fn plain_store(e: &mut Emit<'_>, a: &A) {
    host(e);
    e.get(L_V);
    store(e, a.size);
    e.k64(1);
}

pub(super) fn store_exclusive(e: &mut Emit<'_>, a: &A, at: &At<'_>) {
    address(e, a, at, true);
    slots::get(e, zero_for_stack(a.t));
    e.set(L_V);
    monitor_holds(e, a);
    e.open(IF, I64_T);
    if SHARED_MEMORY {
        shared_store(e, a);
    } else {
        plain_store(e, a);
    }
    e.op(ELSE);
    e.k64(0);
    e.close();
    e.set(L_OLD);
    close_monitor(e);
    e.get(L_OLD);
    e.k64(1);
    e.op(I64_XOR);
    slots::set(e, zero_for_stack(a.s));
}
