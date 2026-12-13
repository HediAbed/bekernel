use kwemu_state::frame::{NZCV_SLOT, TPIDR_SLOT};

use crate::emit::Emit;
use crate::kills::Kills;
use crate::locals::{L_CPU, L_JL, L_NZCV, L_VBASE, L_W, L_X};
use crate::offsets::{EPOCH_PTR_OFF, SEEN_EPOCH_OFF};
use crate::slots::{self, QWORD_ALIGNMENT, local};
use crate::usage::{Use, is_set};
use crate::wasm::{I32_OR, I32_T, I64_LOAD, I64_LOAD32_U, I64_NE, I64_STORE, I64_STORE32, I64_T};

const GENERAL_SLOTS: u8 = 32;
const VECTOR_REGISTERS: u8 = 32;
const WORD_ALIGNMENT: u8 = 2;
const PLAIN_GROUPS: u8 = 1;
const SIMD_GROUPS: u8 = 3;
const V128_T: u8 = 0x7b;
const GROUP_STRIDE: usize = 6;
const THIRD_GROUP_OFFSET: usize = GROUP_STRIDE + GROUP_STRIDE;
const MIN_LOCALS_PAST_JL: u32 = 2;
const NO_OFFSET: u64 = 0;

pub fn load_slot(e: &mut Emit<'_>, opcode: u8, alignment: u8, slot: u8, into: u32) {
    e.get(L_X);
    e.addr();
    e.mem(opcode, alignment, slots::off(slot));
    e.set(into);
}

pub fn store_slot(e: &mut Emit<'_>, opcode: u8, alignment: u8, slot: u8, from: u32) {
    e.get(L_X);
    e.addr();
    e.get(from);
    e.mem(opcode, alignment, slots::off(slot));
}

pub fn prologue(e: &mut Emit<'_>, used: &Use, kills: Kills) {
    let live = (used.read | used.write) & !kills.x;
    for slot in 0..GENERAL_SLOTS {
        if is_set(live, slot) {
            load_slot(e, I64_LOAD, QWORD_ALIGNMENT, slot, local(slot));
        }
    }
    let vector_live = used.vread | used.vwrite;
    for register in 0..VECTOR_REGISTERS {
        if is_set(vector_live, register) {
            slots::load_v(e, register);
        }
    }
    if used.tpidr_read || used.tpidr_write {
        load_slot(e, I64_LOAD, QWORD_ALIGNMENT, TPIDR_SLOT, local(TPIDR_SLOT));
    }
    if (used.flags_read || used.flags_write) && !kills.flags {
        load_slot(e, I64_LOAD32_U, WORD_ALIGNMENT, NZCV_SLOT, L_NZCV);
    }
}

pub fn epilogue(e: &mut Emit<'_>, used: &Use) {
    for slot in 0..GENERAL_SLOTS {
        if is_set(used.write, slot) {
            store_slot(e, I64_STORE, QWORD_ALIGNMENT, slot, local(slot));
        }
    }
    for register in 0..VECTOR_REGISTERS {
        if is_set(used.vwrite, register) {
            slots::store_v(e, register);
        }
    }
    if used.tpidr_write {
        store_slot(e, I64_STORE, QWORD_ALIGNMENT, TPIDR_SLOT, local(TPIDR_SLOT));
    }
    if used.flags_write {
        store_slot(e, I64_STORE32, WORD_ALIGNMENT, NZCV_SLOT, L_NZCV);
    }
}

pub fn locals(e: &mut Emit<'_>) {
    e.op(if e.simd { SIMD_GROUPS } else { PLAIN_GROUPS });
    e.x.locals_at = e.reserve();
    e.op(I64_T);
    if !e.simd {
        return;
    }
    e.reserve();
    e.op(V128_T);
    e.reserve();
    e.op(I32_T);
}

pub fn emit_helpers(e: &mut Emit<'_>) {
    if !e.ok {
        return;
    }
    let first = L_JL + 1;
    let end = (e.top + 1).max(L_JL + MIN_LOCALS_PAST_JL);
    let at = e.x.locals_at;
    if !e.simd {
        return e.write_padded(at, end - first);
    }
    e.write_padded(at, end.min(L_VBASE) - first);
    e.write_padded(at + GROUP_STRIDE, end.clamp(L_VBASE, L_W) - L_VBASE);
    e.write_padded(at + THIRD_GROUP_OFFSET, end.max(L_W) - L_W);
}

pub fn poll(e: &mut Emit<'_>) {
    e.irq_word();
    if !cfg!(feature = "multi-cpu") {
        return;
    }
    e.get(L_CPU);
    e.addr();
    e.mem(I64_LOAD, QWORD_ALIGNMENT, EPOCH_PTR_OFF);
    e.addr();
    e.mem(I64_LOAD, QWORD_ALIGNMENT, NO_OFFSET);
    e.get(L_CPU);
    e.addr();
    e.mem(I64_LOAD, QWORD_ALIGNMENT, SEEN_EPOCH_OFF);
    e.op(I64_NE);
    e.op(I32_OR);
}
