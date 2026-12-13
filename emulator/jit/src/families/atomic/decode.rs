use kwemu_exec::AtomicOperation;
use kwemu_state::field::{Bit, Field, RM, RN, RT, RT2, low_byte};
use kwemu_state::registers::ZERO_OR_STACK;

use super::{A, AtomicKind, Width};

const SIZE: Field = Field::new(31, 30);
const OPCODE: Field = Field::new(14, 12);
const ORDERED_FORM: Bit = Bit::new(23);
const LOAD: Bit = Bit::new(22);
const PAIR_OR_CAS: Bit = Bit::new(21);
const ORDER_ONE: Bit = Bit::new(15);
const SWAP_FORM: Bit = Bit::new(15);

const EXCLUSIVE_MASK: u32 = 0x3f00_0000;
const EXCLUSIVE_VALUE: u32 = 0x0800_0000;
const CLREX_MASK: u32 = 0xffff_f0ff;
const CLREX_VALUE: u32 = 0xd503_305f;
const BARRIER_MASK: u32 = 0xffff_f0df;
const BARRIER_VALUE: u32 = 0xd503_309f;
const ISB_MASK: u32 = 0xffff_f0ff;
const ISB_VALUE: u32 = 0xd503_30df;
const ZERO_BLOCK_MASK: u32 = 0xffff_ffe0;
const ZERO_BLOCK_VALUE: u32 = 0xd50b_7420;
const MEMORY_OPERATION_MASK: u32 = 0x3f20_0c00;
const MEMORY_OPERATION_VALUE: u32 = 0x3820_0000;

const OPCODE_ADD: u32 = 0;
const OPCODE_CLEAR: u32 = 1;
const OPCODE_XOR: u32 = 2;
const OPCODE_SET: u32 = 3;
const OPCODE_SIGNED_MAX: u32 = 4;
const OPCODE_SIGNED_MIN: u32 = 5;
const OPCODE_UNSIGNED_MAX: u32 = 6;
const OPCODE_SWAP: u32 = 0;

fn size_of(raw: u32) -> Width {
    Width::from_field(low_byte(SIZE.get(raw)))
}

fn rs(raw: u32) -> u32 {
    RM.get(raw)
}

fn registers(raw: u32) -> (u8, u8) {
    (low_byte(RT.get(raw)), low_byte(RN.get(raw)))
}

fn access(raw: u32, kind: AtomicKind) -> A {
    let (t, n) = registers(raw);
    A::new(kind, size_of(raw), t, n)
}

fn fixed(kind: AtomicKind) -> A {
    A::new(kind, Width::Byte, low_byte(ZERO_OR_STACK), low_byte(ZERO_OR_STACK))
}

fn ordered(raw: u32) -> Option<A> {
    if rs(raw) != ZERO_OR_STACK || RT2.get(raw) != ZERO_OR_STACK || !ORDER_ONE.is_set(raw) {
        return None;
    }
    Some(access(raw, if LOAD.is_set(raw) { AtomicKind::Ldar } else { AtomicKind::Stlr }))
}

fn compare_swap(raw: u32) -> Option<A> {
    if RT2.get(raw) != ZERO_OR_STACK {
        return None;
    }
    Some(access(raw, AtomicKind::Cas).with_source(low_byte(rs(raw))))
}

fn exclusive(raw: u32) -> Option<A> {
    if PAIR_OR_CAS.is_set(raw) || RT2.get(raw) != ZERO_OR_STACK {
        return None;
    }
    if !LOAD.is_set(raw) {
        return Some(access(raw, AtomicKind::Stxr).with_source(low_byte(rs(raw))));
    }
    if rs(raw) != ZERO_OR_STACK {
        return None;
    }
    Some(access(raw, AtomicKind::Ldxr))
}

fn exclusive_or_ordered(raw: u32) -> Option<A> {
    if !ORDERED_FORM.is_set(raw) {
        return exclusive(raw);
    }
    if PAIR_OR_CAS.is_set(raw) { compare_swap(raw) } else { ordered(raw) }
}

fn operation(raw: u32) -> Option<AtomicOperation> {
    let opcode = OPCODE.get(raw);
    if SWAP_FORM.is_set(raw) {
        return if opcode == OPCODE_SWAP { Some(AtomicOperation::Swap) } else { None };
    }
    Some(match opcode {
        OPCODE_ADD => AtomicOperation::Add,
        OPCODE_CLEAR => AtomicOperation::Clear,
        OPCODE_XOR => AtomicOperation::Xor,
        OPCODE_SET => AtomicOperation::Set,
        OPCODE_SIGNED_MAX => AtomicOperation::SignedMax,
        OPCODE_SIGNED_MIN => AtomicOperation::SignedMin,
        OPCODE_UNSIGNED_MAX => AtomicOperation::UnsignedMax,
        _ => AtomicOperation::UnsignedMin,
    })
}

fn memory_operation(raw: u32) -> Option<A> {
    let op = operation(raw)?;
    Some(access(raw, AtomicKind::Ldop).with_source(low_byte(rs(raw))).with_operation(op))
}

fn zero_block(raw: u32) -> A {
    let (t, _) = registers(raw);
    A::new(AtomicKind::Dczva, Width::Double, t, low_byte(ZERO_OR_STACK))
}

#[must_use]
pub fn decode(raw: u32) -> Option<A> {
    if raw & EXCLUSIVE_MASK == EXCLUSIVE_VALUE {
        return exclusive_or_ordered(raw);
    }
    if raw & CLREX_MASK == CLREX_VALUE {
        return Some(fixed(AtomicKind::Clrex));
    }
    if raw & BARRIER_MASK == BARRIER_VALUE {
        return Some(fixed(AtomicKind::Barrier));
    }
    if raw & ISB_MASK == ISB_VALUE {
        return Some(fixed(AtomicKind::Isb));
    }
    if raw & ZERO_BLOCK_MASK == ZERO_BLOCK_VALUE {
        return Some(zero_block(raw));
    }
    if raw & MEMORY_OPERATION_MASK == MEMORY_OPERATION_VALUE {
        return memory_operation(raw);
    }
    None
}
