use super::emit_util::{LU, get};
use super::kind::{Kind, V};
use super::select::{MEM_POST_IMMEDIATE, PAIR_POST_INDEX, PAIR_PRE_INDEX, SIZE_D, SIZE_S};
use crate::emit::Emit;
use crate::locals::L_VA;
use crate::offsets::{TLB_R_OFF, TLB_W_OFF};
use crate::simd::{
    V128_LOAD, V128_LOAD8_LANE, V128_LOAD8_SPLAT, V128_LOAD32_ZERO, V128_LOAD64_ZERO, V128_STORE,
    V128_STORE8_LANE, V128_STORE32_LANE, V128_STORE64_LANE,
};
use crate::slots;
use crate::usage::At;
use crate::wasm::{I64_ADD, I64_EXT_U};

const FULL_BYTES: u64 = 16;
const HALF_BYTES: u64 = 8;
const NO_ALIGNMENT: u64 = 0;
const FIRST_LANE: u8 = 0;
const PAIR_REGISTERS: u8 = 2;
const QUAD_SIZE: u8 = 4;

fn tlb_offset(load: bool) -> u64 {
    if load { TLB_R_OFF } else { TLB_W_OFF }
}

fn start_access(e: &mut Emit<'_>, at: &At<'_>, load: bool, bytes: u64) {
    e.set(L_VA);
    e.tlb_check(at.k, at.pc, tlb_offset(load), bytes);
    if e.mem32 {
        e.op(I64_EXT_U);
    }
}

fn write_back(e: &mut Emit<'_>, v: &V, step: u64) {
    slots::get(e, v.n);
    e.k64(step);
    e.op(I64_ADD);
    slots::set(e, v.n);
}

fn write_back_structure(e: &mut Emit<'_>, v: &V) {
    slots::get(e, v.n);
    if v.x == MEM_POST_IMMEDIATE {
        e.k64(v.imm);
    } else {
        slots::get(e, v.m);
    }
    e.op(I64_ADD);
    slots::set(e, v.n);
}

pub fn ldst1(e: &mut Emit<'_>, v: &V, at: &At<'_>) {
    let per = if v.q { FULL_BYTES } else { HALF_BYTES };
    let load = v.k == Kind::Ld1;
    slots::get(e, v.n);
    start_access_with_base(e, at, load, per * u64::from(v.sh));
    let mut j: u8 = 0;
    while j < v.sh {
        let register = v.d.wrapping_add(j) & REGISTER_MASK;
        e.get(LU);
        e.addr();
        if load {
            e.vop(if v.q { V128_LOAD } else { V128_LOAD64_ZERO });
            e.uleb(NO_ALIGNMENT);
            e.uleb(per * u64::from(j));
            slots::set_v(e, register);
        } else {
            get(e, register);
            e.vop(if v.q { V128_STORE } else { V128_STORE64_LANE });
            e.uleb(NO_ALIGNMENT);
            e.uleb(per * u64::from(j));
            if !v.q {
                e.op(FIRST_LANE);
            }
        }
        j = j.wrapping_add(1);
    }
    if v.x != 0 {
        write_back_structure(e, v);
    }
}

const REGISTER_MASK: u8 = 31;

fn start_access_with_base(e: &mut Emit<'_>, at: &At<'_>, load: bool, bytes: u64) {
    start_access(e, at, load, bytes);
    e.set(LU);
}

pub fn pair(e: &mut Emit<'_>, v: &V, at: &At<'_>) {
    let bytes = 1_u64 << v.size;
    let load = v.k == Kind::Ldpv;
    slots::get(e, v.n);
    if v.x != PAIR_POST_INDEX {
        e.k64(v.imm);
        e.op(I64_ADD);
    }
    start_access_with_base(e, at, load, u64::from(PAIR_REGISTERS) * bytes);
    let mut j: u8 = 0;
    while j < PAIR_REGISTERS {
        let register = if j == 0 { v.d } else { v.m };
        e.get(LU);
        e.addr();
        if load {
            e.vop(match v.size {
                SIZE_S => V128_LOAD32_ZERO,
                SIZE_D => V128_LOAD64_ZERO,
                _ => V128_LOAD,
            });
            e.uleb(NO_ALIGNMENT);
            e.uleb(bytes * u64::from(j));
            slots::set_v(e, register);
        } else {
            get(e, register);
            e.vop(match v.size {
                SIZE_S => V128_STORE32_LANE,
                SIZE_D => V128_STORE64_LANE,
                _ => V128_STORE,
            });
            e.uleb(NO_ALIGNMENT);
            e.uleb(bytes * u64::from(j));
            if v.size != QUAD_SIZE {
                e.op(FIRST_LANE);
            }
        }
        j = j.wrapping_add(1);
    }
    if v.x == PAIR_POST_INDEX || v.x == PAIR_PRE_INDEX {
        write_back(e, v, v.imm);
    }
}

pub fn single(e: &mut Emit<'_>, v: &V, at: &At<'_>) {
    let bytes = 1_u64 << v.size;
    slots::get(e, v.n);
    e.set(L_VA);
    e.tlb_check(at.k, at.pc, tlb_offset(v.k != Kind::St1s), bytes);
    match v.k {
        Kind::Ld1s => {
            get(e, v.d);
            e.vop(V128_LOAD8_LANE + u32::from(v.size));
            e.uleb(NO_ALIGNMENT);
            e.uleb(NO_ALIGNMENT);
            e.op(v.idx[0]);
            slots::set_v(e, v.d);
        }
        Kind::St1s => {
            get(e, v.d);
            e.vop(V128_STORE8_LANE + u32::from(v.size));
            e.uleb(NO_ALIGNMENT);
            e.uleb(NO_ALIGNMENT);
            e.op(v.idx[0]);
        }
        _ => {
            e.vop(V128_LOAD8_SPLAT + u32::from(v.size));
            e.uleb(NO_ALIGNMENT);
            e.uleb(NO_ALIGNMENT);
            slots::set_vq(e, v.d, v.q);
        }
    }
    if v.x != 0 {
        write_back_structure(e, v);
    }
}
