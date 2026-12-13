use kwemu_decode::{Kind, Op};
use kwemu_state::field::{BYTE_BITS, DOUBLE_WORD_BITS, LOW_WORD_MASK, WORD_BITS};
use kwemu_state::frame::ZR_SLOT;

use super::access::{
    Addressing, BYTE, DOUBLE, HALF, MAX_ADDRESSING_MODE, MODE_WRITEBACK, QUAD, WORD, addressing, bytes,
    is_store, width,
};
use crate::dispatch::{Family, family};
use crate::emit::Emit;
use crate::locals::{L_CACHE, L_MEM, L_VA};
use crate::offsets::{TLB_R_OFF, TLB_W_OFF};
use crate::placement::Placement;
use crate::simd::{V128_LOAD, V128_STORE};
use crate::slots::{self, vector_register};
use crate::spans::Role;
use crate::usage::{At, Use, vbit, xbit};
use crate::wasm::{
    I64_ADD, I64_AND, I64_EXT_U, I64_LOAD, I64_LOAD8_S, I64_LOAD8_U, I64_LOAD16_S, I64_LOAD16_U,
    I64_LOAD32_S, I64_LOAD32_U, I64_SHL, I64_SHR_S, I64_STORE, I64_STORE8, I64_STORE16, I64_STORE32,
};

const L_HOST: u32 = L_MEM;
const SHIFT_COUNT_MASK: u8 = 63;
const MAX_SCALAR_LOG2: u8 = 3;
const SIGN_EXTENDED_W_FORM: u8 = 1;
const PARTS_AFTER_FIRST: [u64; 3] = [8, 16, 24];
type QuadParts = [(u64, u8); PARTS_AFTER_FIRST.len()];
const NO_ALIGNMENT: u8 = 0;

#[must_use]
pub fn supported(op: &Op) -> bool {
    match op.kind {
        Kind::Ldr8I
        | Kind::Ldr16I
        | Kind::Ldr32I
        | Kind::Ldr64I
        | Kind::Ldr8W
        | Kind::Ldr16W
        | Kind::Ldr32W
        | Kind::Ldr64W
        | Kind::Ldr8R
        | Kind::Ldr16R
        | Kind::Ldr32R
        | Kind::Ldr64R => {
            let extension = u64::from(DOUBLE_WORD_BITS) - u64::from(BYTE_BITS) * width(op.kind);
            (op.d == 0 || u64::from(op.d) == extension) && op.g <= SIGN_EXTENDED_W_FORM
        }
        Kind::Ldp32 | Kind::Ldp32W => op.d == 0 || u32::from(op.d) == WORD_BITS,
        Kind::LdrV => op.d <= MAX_SCALAR_LOG2 && op.e <= MAX_ADDRESSING_MODE,
        _ => family(op.kind) == Family::Mem,
    }
}

fn data(slot: u8) -> Use {
    Use { read: xbit(slot), vread: vbit(slot), ..Use::default() }
}

fn store_usage(op: &Op, base: u32, index: u32, writeback: bool) -> Use {
    let mut usage = data(op.a);
    usage.read |= base | index;
    if writeback {
        usage.write = base;
    }
    usage
}

fn pair_store_usage(op: &Op, base: u32, writeback: bool) -> Use {
    let mut usage = data(op.a);
    usage.add(data(op.c));
    usage.read |= base;
    if writeback {
        usage.write = base;
    }
    usage
}

fn scalar_vector_usage(op: &Op, base: u32) -> Use {
    let indexed = op.kind == Kind::LdrQR || (op.kind == Kind::LdrV && op.e == MAX_ADDRESSING_MODE);
    let written = if op.kind == Kind::LdrV && op.e == MODE_WRITEBACK { base } else { 0 };
    Use {
        read: base | if indexed { xbit(op.c) } else { 0 },
        write: written,
        vwrite: vbit(op.a),
        ..Use::default()
    }
}

#[must_use]
pub fn usage(op: &Op) -> Use {
    let base = xbit(op.b);
    match op.kind {
        Kind::Ldr8I | Kind::Ldr16I | Kind::Ldr32I | Kind::Ldr64I => {
            Use { read: base, write: xbit(op.a), ..Use::default() }
        }
        Kind::Ldr8W | Kind::Ldr16W | Kind::Ldr32W | Kind::Ldr64W => {
            Use { read: base, write: base | xbit(op.a), ..Use::default() }
        }
        Kind::Ldr8R | Kind::Ldr16R | Kind::Ldr32R | Kind::Ldr64R => {
            Use { read: base | xbit(op.c), write: xbit(op.a), ..Use::default() }
        }
        Kind::Str8I | Kind::Str16I | Kind::Str32I | Kind::Str64I => store_usage(op, base, 0, false),
        Kind::Str8W | Kind::Str16W | Kind::Str32W | Kind::Str64W => store_usage(op, base, 0, true),
        Kind::Str8R | Kind::Str16R | Kind::Str32R | Kind::Str64R => store_usage(op, base, xbit(op.c), false),
        Kind::Ldp32 | Kind::Ldp64 => Use { read: base, write: xbit(op.a) | xbit(op.c), ..Use::default() },
        Kind::Ldp32W | Kind::Ldp64W => {
            Use { read: base, write: base | xbit(op.a) | xbit(op.c), ..Use::default() }
        }
        Kind::Stp32 | Kind::Stp64 => pair_store_usage(op, base, false),
        Kind::Stp32W | Kind::Stp64W => pair_store_usage(op, base, true),
        Kind::LdrV | Kind::LdrQI | Kind::LdrQR => scalar_vector_usage(op, base),
        Kind::LdrQW => Use { read: base, write: base, vwrite: vbit(op.a), ..Use::default() },
        Kind::StrQI | Kind::StrQR => Use {
            read: base | if op.kind == Kind::StrQR { xbit(op.c) } else { 0 },
            vread: vbit(op.a),
            ..Use::default()
        },
        Kind::StrQW => Use { read: base, write: base, vread: vbit(op.a), ..Use::default() },
        Kind::LdpQ => Use { read: base, vwrite: vbit(op.a) | vbit(op.c), ..Use::default() },
        Kind::LdpQW => Use { read: base, write: base, vwrite: vbit(op.a) | vbit(op.c), ..Use::default() },
        Kind::StpQ => Use { read: base, vread: vbit(op.a) | vbit(op.c), ..Use::default() },
        Kind::StpQW => Use { read: base, write: base, vread: vbit(op.a) | vbit(op.c), ..Use::default() },
        _ => Use::default(),
    }
}

fn va_imm(e: &mut Emit<'_>, base: u8, offset: u64) {
    if base == ZR_SLOT {
        Placement::pc(e, offset);
    } else {
        slots::get(e, base);
        if offset != 0 {
            e.k64(offset);
            e.op(I64_ADD);
        }
    }
    e.set(L_VA);
}

fn va_reg(e: &mut Emit<'_>, base: u8, index: u8, s1: u8, s2: u8, mask: u64) {
    slots::get(e, base);
    slots::get(e, index);
    if s1 & SHIFT_COUNT_MASK != 0 {
        e.k64(u64::from(s1 & SHIFT_COUNT_MASK));
        e.op(I64_SHL);
    }
    if s2 & SHIFT_COUNT_MASK != 0 {
        e.k64(u64::from(s2 & SHIFT_COUNT_MASK));
        e.op(I64_SHR_S);
    }
    if mask != u64::MAX {
        e.k64(mask);
        e.op(I64_AND);
    }
    e.op(I64_ADD);
    e.set(L_VA);
}

fn plain_address(e: &mut Emit<'_>, op: &Op) {
    match addressing(op) {
        Addressing::Offset(offset) => va_imm(e, op.b, offset),
        Addressing::Register { index, left, right, mask } => va_reg(e, op.b, index, left, right, mask),
    }
}

fn writeback(e: &mut Emit<'_>, op: &Op) {
    if op.imm == 0 {
        return;
    }
    slots::get(e, op.b);
    e.k64(op.imm);
    e.op(I64_ADD);
    slots::set(e, op.b);
}

fn keep_host(e: &mut Emit<'_>) {
    if e.mem32 {
        e.op(I64_EXT_U);
    }
    e.tee(L_HOST);
    e.addr();
}

#[derive(Clone, Copy, Debug)]
struct Target {
    local: u32,
    offset: u64,
}

impl Target {
    fn keep(self, e: &mut Emit<'_>) {
        if self.local == L_HOST {
            keep_host(e);
        }
    }

    fn again(self, e: &mut Emit<'_>) {
        e.get(self.local);
        e.addr();
    }
}

fn cache_local(slot: u8) -> u32 {
    L_CACHE + u32::from(slot)
}

const fn tlb_table(write: bool) -> u64 {
    if write { TLB_W_OFF } else { TLB_R_OFF }
}

fn access(e: &mut Emit<'_>, op: &Op, at: &At<'_>) -> Target {
    match e.x.spans.role(at.k) {
        Role::Alone => {
            plain_address(e, op);
            e.tlb_check(at.k, at.pc, tlb_table(is_store(op.kind)), bytes(op));
            Target { local: L_HOST, offset: 0 }
        }
        Role::Anchor { slot, start, span, at: offset, write } => {
            va_imm(e, op.b, i64::from(start).cast_unsigned());
            e.tlb_probe(at.k, at.pc, tlb_table(write), u64::from(span));
            let local = cache_local(slot);
            e.tee(local);
            e.addr();
            Target { local, offset: u64::from(offset) }
        }
        Role::Shared { slot, at: offset } => {
            e.x.shared = e.x.shared.saturating_add(1);
            let local = cache_local(slot);
            e.get(local);
            e.addr();
            Target { local, offset: u64::from(offset) }
        }
    }
}

fn vmem(e: &mut Emit<'_>, code: u32, offset: u64) {
    e.vop(code);
    e.uleb(0);
    e.uleb(offset);
}

fn load_op(size: u64, signed: bool) -> u8 {
    match (size, signed) {
        (BYTE, true) => I64_LOAD8_S,
        (BYTE, false) => I64_LOAD8_U,
        (HALF, true) => I64_LOAD16_S,
        (HALF, false) => I64_LOAD16_U,
        (WORD, true) => I64_LOAD32_S,
        (WORD, false) => I64_LOAD32_U,
        _ => I64_LOAD,
    }
}

fn store_op(size: u64) -> u8 {
    match size {
        BYTE => I64_STORE8,
        HALF => I64_STORE16,
        WORD => I64_STORE32,
        _ => I64_STORE,
    }
}

fn is_writeback_single(kind: Kind) -> bool {
    matches!(kind, Kind::Ldr8W | Kind::Ldr16W | Kind::Ldr32W | Kind::Ldr64W)
}

fn load_single(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    let size = width(op.kind);
    let wb = is_writeback_single(op.kind);
    let target = access(e, op, at);
    let signed = op.d != 0;
    e.mem(load_op(size, signed), NO_ALIGNMENT, target.offset);
    if signed && op.g & SIGN_EXTENDED_W_FORM != 0 {
        e.k64(LOW_WORD_MASK);
        e.op(I64_AND);
    }
    if wb && op.a != op.b {
        writeback(e, op);
    }
    slots::set(e, op.a);
}

fn store_single(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    let size = width(op.kind);
    let wb = matches!(op.kind, Kind::Str8W | Kind::Str16W | Kind::Str32W | Kind::Str64W);
    let target = access(e, op, at);
    slots::get(e, op.a);
    e.mem(store_op(size), NO_ALIGNMENT, target.offset);
    if wb {
        writeback(e, op);
    }
}

fn load_pair(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    let size = width(op.kind);
    let wb = matches!(op.kind, Kind::Ldp32W | Kind::Ldp64W);
    let target = access(e, op, at);
    target.keep(e);
    let signed = op.d != 0;
    e.mem(load_op(size, signed), NO_ALIGNMENT, target.offset);
    slots::set(e, op.a);
    target.again(e);
    e.mem(load_op(size, signed), NO_ALIGNMENT, target.offset + size);
    slots::set(e, op.c);
    if wb && op.b != op.a && op.b != op.c {
        writeback(e, op);
    }
}

fn store_pair(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    let size = width(op.kind);
    let wb = matches!(op.kind, Kind::Stp32W | Kind::Stp64W);
    let target = access(e, op, at);
    target.keep(e);
    slots::get(e, op.a);
    e.mem(store_op(size), NO_ALIGNMENT, target.offset);
    target.again(e);
    slots::get(e, op.c);
    e.mem(store_op(size), NO_ALIGNMENT, target.offset + size);
    if wb {
        writeback(e, op);
    }
}

fn load_scalar_vector(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    let n = bytes(op);
    let target = access(e, op, at);
    e.mem(load_op(n, false), NO_ALIGNMENT, target.offset);
    if op.e == MODE_WRITEBACK {
        writeback(e, op);
    }
    slots::set_scalar(e, op.a);
}

fn load_quad(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    let target = access(e, op, at);
    if e.simd {
        vmem(e, V128_LOAD, target.offset);
        slots::set_v(e, vector_register(op.a));
    } else {
        target.keep(e);
        e.mem(I64_LOAD, NO_ALIGNMENT, target.offset);
        slots::set(e, op.a);
        target.again(e);
        e.mem(I64_LOAD, NO_ALIGNMENT, target.offset + DOUBLE);
        slots::set(e, op.a.wrapping_add(1));
    }
    if op.kind == Kind::LdrQW {
        writeback(e, op);
    }
}

fn store_quad(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    let target = access(e, op, at);
    if e.simd {
        slots::get_v(e, vector_register(op.a));
        vmem(e, V128_STORE, target.offset);
    } else {
        target.keep(e);
        slots::get(e, op.a);
        e.mem(I64_STORE, NO_ALIGNMENT, target.offset);
        target.again(e);
        slots::get(e, op.a.wrapping_add(1));
        e.mem(I64_STORE, NO_ALIGNMENT, target.offset + DOUBLE);
    }
    if op.kind == Kind::StrQW {
        writeback(e, op);
    }
}

fn quad_parts(op: &Op) -> QuadParts {
    let [first, second, third] = PARTS_AFTER_FIRST;
    [(first, op.a.wrapping_add(1)), (second, op.c), (third, op.c.wrapping_add(1))]
}

fn load_pair_quad(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    let target = access(e, op, at);
    target.keep(e);
    if e.simd {
        vmem(e, V128_LOAD, target.offset);
        slots::set_v(e, vector_register(op.a));
        target.again(e);
        vmem(e, V128_LOAD, target.offset + QUAD);
        slots::set_v(e, vector_register(op.c));
    } else {
        e.mem(I64_LOAD, NO_ALIGNMENT, target.offset);
        slots::set(e, op.a);
        for (offset, slot) in quad_parts(op) {
            target.again(e);
            e.mem(I64_LOAD, NO_ALIGNMENT, target.offset + offset);
            slots::set(e, slot);
        }
    }
    if op.kind == Kind::LdpQW {
        writeback(e, op);
    }
}

fn store_pair_quad(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    let target = access(e, op, at);
    target.keep(e);
    if e.simd {
        slots::get_v(e, vector_register(op.a));
        vmem(e, V128_STORE, target.offset);
        target.again(e);
        slots::get_v(e, vector_register(op.c));
        vmem(e, V128_STORE, target.offset + QUAD);
    } else {
        slots::get(e, op.a);
        e.mem(I64_STORE, NO_ALIGNMENT, target.offset);
        for (offset, slot) in quad_parts(op) {
            target.again(e);
            slots::get(e, slot);
            e.mem(I64_STORE, NO_ALIGNMENT, target.offset + offset);
        }
    }
    if op.kind == Kind::StpQW {
        writeback(e, op);
    }
}

pub fn emit(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    match op.kind {
        Kind::Ldr8I
        | Kind::Ldr16I
        | Kind::Ldr32I
        | Kind::Ldr64I
        | Kind::Ldr8W
        | Kind::Ldr16W
        | Kind::Ldr32W
        | Kind::Ldr64W
        | Kind::Ldr8R
        | Kind::Ldr16R
        | Kind::Ldr32R
        | Kind::Ldr64R => load_single(e, op, at),
        Kind::Str8I
        | Kind::Str16I
        | Kind::Str32I
        | Kind::Str64I
        | Kind::Str8W
        | Kind::Str16W
        | Kind::Str32W
        | Kind::Str64W
        | Kind::Str8R
        | Kind::Str16R
        | Kind::Str32R
        | Kind::Str64R => store_single(e, op, at),
        Kind::Ldp32 | Kind::Ldp64 | Kind::Ldp32W | Kind::Ldp64W => load_pair(e, op, at),
        Kind::Stp32 | Kind::Stp64 | Kind::Stp32W | Kind::Stp64W => store_pair(e, op, at),
        Kind::LdrV => load_scalar_vector(e, op, at),
        Kind::LdrQI | Kind::LdrQW | Kind::LdrQR => load_quad(e, op, at),
        Kind::StrQI | Kind::StrQW | Kind::StrQR => store_quad(e, op, at),
        Kind::LdpQ | Kind::LdpQW => load_pair_quad(e, op, at),
        Kind::StpQ | Kind::StpQW => store_pair_quad(e, op, at),
        _ => {}
    }
}
