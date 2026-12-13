use kwemu_exec::AtomicOperation;
use kwemu_state::field::DOUBLE_WORD_BITS;

use super::access::{address, atomic_access, host, load, store};
use super::layout::{L_COMPARE, L_NEW, L_OLD, L_V, SHARED_MEMORY};
use super::{A, Width, zero_for_stack};
use crate::emit::Emit;
use crate::slots;
use crate::usage::At;
use crate::wasm::{
    BR, I64_ADD, I64_AND, I64_EQ, I64_GT_S, I64_GT_U, I64_LT_S, I64_LT_U, I64_NE, I64_OR, I64_SHL, I64_SHR_S,
    I64_XOR, IF, LOOP, SELECT, VOID_T,
};

const LOOP_DEPTH: u64 = 1;

fn sign_extended(e: &mut Emit<'_>, local: u32, size: Width) {
    e.get(local);
    if size == Width::Double {
        return;
    }
    let shift = u64::from(DOUBLE_WORD_BITS) - size.bits();
    e.k64(shift);
    e.op(I64_SHL);
    e.k64(shift);
    e.op(I64_SHR_S);
}

fn old_and_operand(e: &mut Emit<'_>) {
    e.get(L_OLD);
    e.get(L_V);
}

fn arithmetic(e: &mut Emit<'_>, opcode: u8) {
    old_and_operand(e);
    e.op(opcode);
}

fn bit_clear(e: &mut Emit<'_>) {
    old_and_operand(e);
    e.k64(u64::MAX);
    e.op(I64_XOR);
    e.op(I64_AND);
}

fn signed_choice(e: &mut Emit<'_>, op: AtomicOperation, size: Width) {
    old_and_operand(e);
    sign_extended(e, L_OLD, size);
    sign_extended(e, L_V, size);
    e.op(if op == AtomicOperation::SignedMax { I64_GT_S } else { I64_LT_S });
    e.op(SELECT);
}

fn unsigned_choice(e: &mut Emit<'_>, op: AtomicOperation, size: Width) {
    old_and_operand(e);
    e.get(L_OLD);
    e.get(L_V);
    if size != Width::Double {
        e.k64(size.mask());
        e.op(I64_AND);
    }
    e.op(if op == AtomicOperation::UnsignedMax { I64_GT_U } else { I64_LT_U });
    e.op(SELECT);
}

fn apply(e: &mut Emit<'_>, op: AtomicOperation, size: Width) {
    match op {
        AtomicOperation::Add => arithmetic(e, I64_ADD),
        AtomicOperation::Xor => arithmetic(e, I64_XOR),
        AtomicOperation::Set => arithmetic(e, I64_OR),
        AtomicOperation::Clear => bit_clear(e),
        AtomicOperation::Swap => e.get(L_V),
        AtomicOperation::SignedMax | AtomicOperation::SignedMin => signed_choice(e, op, size),
        AtomicOperation::UnsignedMax | AtomicOperation::UnsignedMin => unsigned_choice(e, op, size),
    }
}

fn single_instruction_code(op: AtomicOperation, size: Width) -> u8 {
    let codes = size.codes();
    match op {
        AtomicOperation::Add => codes.add,
        AtomicOperation::Clear => codes.and,
        AtomicOperation::Xor => codes.xor,
        AtomicOperation::Set => codes.or,
        _ => codes.exchange,
    }
}

fn single_instruction(e: &mut Emit<'_>, op: AtomicOperation, size: Width) {
    host(e);
    e.get(L_V);
    if op == AtomicOperation::Clear {
        e.k64(u64::MAX);
        e.op(I64_XOR);
    }
    atomic_access(e, single_instruction_code(op, size), size);
    e.set(L_OLD);
}

fn exchange_loop(e: &mut Emit<'_>, op: AtomicOperation, size: Width) {
    host(e);
    load(e, size);
    e.set(L_OLD);
    e.open(LOOP, VOID_T);
    host(e);
    e.get(L_OLD);
    apply(e, op, size);
    atomic_access(e, size.codes().compare_exchange, size);
    e.tee(L_NEW);
    e.get(L_OLD);
    e.op(I64_NE);
    e.open(IF, VOID_T);
    e.get(L_NEW);
    e.set(L_OLD);
    e.op(BR);
    e.uleb(LOOP_DEPTH);
    e.close();
    e.close();
}

fn read_modify_write(e: &mut Emit<'_>, op: AtomicOperation, size: Width) {
    host(e);
    load(e, size);
    e.set(L_OLD);
    host(e);
    apply(e, op, size);
    store(e, size);
}

pub(super) fn load_operate(e: &mut Emit<'_>, a: &A, at: &At<'_>) {
    address(e, a, at, true);
    slots::get(e, zero_for_stack(a.s));
    e.set(L_V);
    if !SHARED_MEMORY {
        read_modify_write(e, a.op, a.size);
    } else if matches!(
        a.op,
        AtomicOperation::Add
            | AtomicOperation::Clear
            | AtomicOperation::Xor
            | AtomicOperation::Set
            | AtomicOperation::Swap
    ) {
        single_instruction(e, a.op, a.size);
    } else {
        exchange_loop(e, a.op, a.size);
    }
    e.get(L_OLD);
    slots::set(e, zero_for_stack(a.t));
}

fn masked_source(e: &mut Emit<'_>, a: &A) {
    slots::get(e, zero_for_stack(a.s));
    if a.size != Width::Double {
        e.k64(a.size.mask());
        e.op(I64_AND);
    }
}

fn plain_compare_swap(e: &mut Emit<'_>, size: Width) {
    host(e);
    load(e, size);
    e.tee(L_OLD);
    e.get(L_COMPARE);
    e.op(I64_EQ);
    e.open(IF, VOID_T);
    host(e);
    e.get(L_V);
    store(e, size);
    e.close();
}

fn shared_compare_swap(e: &mut Emit<'_>, size: Width) {
    host(e);
    e.get(L_COMPARE);
    e.get(L_V);
    atomic_access(e, size.codes().compare_exchange, size);
    e.set(L_OLD);
}

pub(super) fn compare_swap(e: &mut Emit<'_>, a: &A, at: &At<'_>) {
    address(e, a, at, true);
    masked_source(e, a);
    e.set(L_COMPARE);
    slots::get(e, zero_for_stack(a.t));
    e.set(L_V);
    if SHARED_MEMORY {
        shared_compare_swap(e, a.size);
    } else {
        plain_compare_swap(e, a.size);
    }
    e.get(L_OLD);
    slots::set(e, zero_for_stack(a.s));
}
