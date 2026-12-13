use super::common::pick;
use super::emit_util::{I32_ADD, LQ, LU, LW, get, k128, ror, shr_lanes, shuffle};
use super::kind::{Kind, V};
use super::opcode::ADD;
use super::select::{SIZE_D, SIZE_S};
use crate::emit::Emit;
use crate::families::generic_fast::low_half;
use crate::simd::{
    I32X4_EXTRACT_LANE, I32X4_REPLACE_LANE, I32X4_SPLAT, I64X2_EXTRACT_LANE, I64X2_REPLACE_LANE, I64X2_SPLAT,
    V128_XOR,
};
use crate::slots;
use crate::wasm::{
    I32_AND, I32_OR, I32_ROTL, I32_ROTR, I32_XOR, I64_ADD, I64_AND, I64_EXT_U, I64_OR, I64_ROTR, I64_XOR,
};

const SIGMA_TERMS: usize = 3;
const WORDS: usize = 4;
const NEXT: u32 = 1;
const Y_LOCAL: u32 = LW + 4;
const SHA1_ROTATE_X: i32 = 5;
const SHA1_ROTATE_Y: i32 = 30;
const SHA1H_ROTATE: i32 = 30;
const SHA1_SU1_FIRST: u8 = 31;
const SHA1_SU1_SECOND: u8 = 30;
const SHA256_SIGMA_BIG1: [u8; SIGMA_TERMS] = [6, 11, 25];
const SHA256_SIGMA_BIG0: [u8; SIGMA_TERMS] = [2, 13, 22];
const SHA256_SIGMA_SMALL0: [u8; SIGMA_TERMS] = [7, 18, 3];
const SHA256_SIGMA_SMALL1: [u8; SIGMA_TERMS] = [17, 19, 10];
const SHA512_SIGMA_SMALL0: [u8; SIGMA_TERMS] = [1, 8, 7];
const SHA512_SIGMA_SMALL1: [u8; SIGMA_TERMS] = [19, 61, 6];
const SHA512_SIGMA_BIG1: [u8; SIGMA_TERMS] = [14, 18, 41];
const SHA512_SIGMA_BIG0: [u8; SIGMA_TERMS] = [28, 34, 39];
const SHA1SU0_SHUFFLE: [u8; 16] = [8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23];
const SHIFT_WORD_LEFT: [u8; 16] = [4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19];
const SU1_TOP_WORD: [u8; 16] = [16, 17, 18, 19, 16, 17, 18, 19, 16, 17, 18, 19, 0, 1, 2, 3];
const SU1_HIGH_PAIR: [u8; 16] = [8, 9, 10, 11, 12, 13, 14, 15, 8, 9, 10, 11, 12, 13, 14, 15];
const SU1_DUPLICATE_LOW: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 0, 1, 2, 3, 4, 5, 6, 7];
const SU1_JOIN: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 24, 25, 26, 27, 28, 29, 30, 31];
const SHA512_SU0_SHUFFLE: [u8; 16] = [8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23];
const W_BASE: u32 = 8;
const Y_BASE: u32 = 4;
const T_WORD: u32 = 12;
const W0: u32 = LU;
const W1: u32 = LU + 1;
const X0: u32 = LU + 2;
const X1: u32 = LU + 3;
const Y0: u32 = LU + 4;
const Y1: u32 = LU + 5;
const HI: u32 = LU + 6;
const TMP: u32 = LU + 7;
const FIRST_SU1_SCRATCH: u32 = 2;

fn locals4(base: u32) -> [u32; WORDS] {
    let mut locals = [base; WORDS];
    let mut i: u32 = 0;
    for local in &mut locals {
        *local = base + i;
        i += NEXT;
    }
    locals
}

fn lanes32(e: &mut Emit<'_>, register: u8, locals: &[u32; WORDS]) {
    let mut i: u8 = 0;
    while usize::from(i) < WORDS {
        get(e, register);
        e.vlane(I32X4_EXTRACT_LANE, i);
        e.set(locals[usize::from(i)]);
        i = i.wrapping_add(1);
    }
}

fn build_i32x4(e: &mut Emit<'_>, locals: &[u32; WORDS]) {
    let [first, ..] = *locals;
    e.get(first);
    e.vop(I32X4_SPLAT);
    let mut i: u8 = 1;
    while usize::from(i) < WORDS {
        e.get(locals[usize::from(i)]);
        e.vlane(I32X4_REPLACE_LANE, i);
        i = i.wrapping_add(1);
    }
}

pub fn sha1h(e: &mut Emit<'_>, v: &V) {
    get(e, v.n);
    e.vlane(I32X4_EXTRACT_LANE, 0);
    e.k32(SHA1H_ROTATE);
    e.op(I32_ROTL);
    e.op(I64_EXT_U);
    slots::set_scalar(e, low_half(v.d));
}

fn sha1_function(e: &mut Emit<'_>, kind: Kind, x: &[u32; WORDS]) {
    let [_, x1, x2, x3] = *x;
    match kind {
        Kind::Sha1c => {
            e.get(x2);
            e.get(x3);
            e.op(I32_XOR);
            e.get(x1);
            e.op(I32_AND);
            e.get(x3);
            e.op(I32_XOR);
        }
        Kind::Sha1p => {
            e.get(x1);
            e.get(x2);
            e.op(I32_XOR);
            e.get(x3);
            e.op(I32_XOR);
        }
        _ => {
            e.get(x1);
            e.get(x2);
            e.op(I32_AND);
            e.get(x1);
            e.get(x2);
            e.op(I32_OR);
            e.get(x3);
            e.op(I32_AND);
            e.op(I32_OR);
        }
    }
}

pub fn sha1(e: &mut Emit<'_>, v: &V) {
    let mut state = locals4(LW);
    let mut carry = Y_LOCAL;
    let words = locals4(LW + W_BASE);
    lanes32(e, v.d, &state);
    get(e, v.n);
    e.vlane(I32X4_EXTRACT_LANE, 0);
    e.set(carry);
    lanes32(e, v.m, &words);
    for word in words {
        let [s0, s1, s2, s3] = state;
        e.get(carry);
        e.get(s0);
        e.k32(SHA1_ROTATE_X);
        e.op(I32_ROTL);
        e.op(I32_ADD);
        sha1_function(e, v.k, &state);
        e.op(I32_ADD);
        e.get(word);
        e.op(I32_ADD);
        e.set(carry);
        e.get(s1);
        e.k32(SHA1_ROTATE_Y);
        e.op(I32_ROTL);
        e.set(s1);
        state = [carry, s0, s1, s2];
        carry = s3;
    }
    build_i32x4(e, &state);
    slots::set_v(e, v.d);
}

pub fn sha1su0(e: &mut Emit<'_>, v: &V) {
    get(e, v.d);
    get(e, v.n);
    shuffle(e, &SHA1SU0_SHUFFLE);
    get(e, v.d);
    e.vop(V128_XOR);
    get(e, v.m);
    e.vop(V128_XOR);
    slots::set_v(e, v.d);
}

pub fn sha1su1(e: &mut Emit<'_>, v: &V) {
    get(e, v.d);
    get(e, v.n);
    k128(e, 0, 0);
    shuffle(e, &SHIFT_WORD_LEFT);
    e.vop(V128_XOR);
    e.set(LQ);
    ror(e, LQ, SHA1_SU1_FIRST, false);
    e.get(LQ);
    k128(e, 0, 0);
    shuffle(e, &SU1_TOP_WORD);
    e.set(LQ + 1);
    ror(e, LQ + 1, SHA1_SU1_SECOND, false);
    e.vop(V128_XOR);
    slots::set_v(e, v.d);
}

fn big_sigma32(e: &mut Emit<'_>, local: u32, amounts: [u8; SIGMA_TERMS]) {
    for (i, amount) in amounts.into_iter().enumerate() {
        e.get(local);
        e.k32(i32::from(amount));
        e.op(I32_ROTR);
        if i > 0 {
            e.op(I32_XOR);
        }
    }
}

pub fn sha256(e: &mut Emit<'_>, v: &V) {
    let first = v.k == Kind::Sha256h;
    let mut upper = locals4(LW);
    let mut lower = locals4(LW + Y_BASE);
    let words = locals4(LW + W_BASE);
    let total = LW + T_WORD;
    lanes32(e, if first { v.d } else { v.n }, &upper);
    lanes32(e, if first { v.n } else { v.d }, &lower);
    lanes32(e, v.m, &words);
    for word in words {
        let [u0, u1, u2, u3] = upper;
        let [l0, l1, l2, l3] = lower;
        e.get(l3);
        big_sigma32(e, l0, SHA256_SIGMA_BIG1);
        e.op(I32_ADD);
        e.get(l1);
        e.get(l2);
        e.op(I32_XOR);
        e.get(l0);
        e.op(I32_AND);
        e.get(l2);
        e.op(I32_XOR);
        e.op(I32_ADD);
        e.get(word);
        e.op(I32_ADD);
        e.tee(total);
        e.get(u3);
        e.op(I32_ADD);
        e.set(u3);
        e.get(total);
        big_sigma32(e, u0, SHA256_SIGMA_BIG0);
        e.op(I32_ADD);
        e.get(u0);
        e.get(u1);
        e.op(I32_AND);
        e.get(u0);
        e.get(u1);
        e.op(I32_OR);
        e.get(u2);
        e.op(I32_AND);
        e.op(I32_OR);
        e.op(I32_ADD);
        e.set(l3);
        upper = [l3, u0, u1, u2];
        lower = [u3, l0, l1, l2];
    }
    build_i32x4(e, if first { &upper } else { &lower });
    slots::set_v(e, v.d);
}

fn sigma_vector(e: &mut Emit<'_>, local: u32, k: [u8; SIGMA_TERMS], wide: bool) {
    let [first, second, shift] = k;
    ror(e, local, first, wide);
    ror(e, local, second, wide);
    e.vop(V128_XOR);
    shr_lanes(e, local, shift, wide);
    e.vop(V128_XOR);
}

pub fn sha256su0(e: &mut Emit<'_>, v: &V) {
    get(e, v.d);
    get(e, v.n);
    shuffle(e, &SHIFT_WORD_LEFT);
    e.set(LQ);
    get(e, v.d);
    sigma_vector(e, LQ, SHA256_SIGMA_SMALL0, false);
    e.vop(pick(&ADD, SIZE_S));
    slots::set_v(e, v.d);
}

pub fn sha256su1(e: &mut Emit<'_>, v: &V) {
    let add = pick(&ADD, SIZE_S);
    get(e, v.d);
    get(e, v.n);
    get(e, v.m);
    shuffle(e, &SHIFT_WORD_LEFT);
    e.vop(add);
    e.set(LQ);
    get(e, v.m);
    get(e, v.m);
    shuffle(e, &SU1_HIGH_PAIR);
    e.set(LQ + 1);
    e.get(LQ);
    sigma_vector(e, LQ + 1, SHA256_SIGMA_SMALL1, false);
    e.vop(add);
    e.set(LQ + FIRST_SU1_SCRATCH);
    e.get(LQ + FIRST_SU1_SCRATCH);
    e.get(LQ + FIRST_SU1_SCRATCH);
    shuffle(e, &SU1_DUPLICATE_LOW);
    e.set(LQ + 1);
    e.get(LQ + FIRST_SU1_SCRATCH);
    e.get(LQ);
    sigma_vector(e, LQ + 1, SHA256_SIGMA_SMALL1, false);
    e.vop(add);
    shuffle(e, &SU1_JOIN);
    slots::set_v(e, v.d);
}

fn big_sigma64(e: &mut Emit<'_>, local: u32, amounts: [u8; SIGMA_TERMS]) {
    for (i, amount) in amounts.into_iter().enumerate() {
        e.get(local);
        e.k64(u64::from(amount));
        e.op(I64_ROTR);
        if i > 0 {
            e.op(I64_XOR);
        }
    }
}

fn choose64(e: &mut Emit<'_>, x: u32, y: u32, z: u32) {
    e.get(y);
    e.get(z);
    e.op(I64_XOR);
    e.get(x);
    e.op(I64_AND);
    e.get(z);
    e.op(I64_XOR);
}

fn majority64(e: &mut Emit<'_>, x: u32, y: u32, z: u32) {
    e.get(x);
    e.get(y);
    e.op(I64_AND);
    e.get(x);
    e.get(y);
    e.op(I64_OR);
    e.get(z);
    e.op(I64_AND);
    e.op(I64_OR);
}

pub fn sha512(e: &mut Emit<'_>, v: &V) {
    let sources = [(v.d, 0), (v.d, 1), (v.n, 0), (v.n, 1), (v.m, 0), (v.m, 1)];
    for (i, (register, lane)) in sources.into_iter().enumerate() {
        get(e, register);
        e.vlane(I64X2_EXTRACT_LANE, lane);
        e.set(LU + u32::try_from(i).unwrap_or_default());
    }
    let (hi, tmp) = (HI, TMP);
    if v.k == Kind::Sha512h {
        choose64(e, Y1, X0, X1);
        big_sigma64(e, Y1, SHA512_SIGMA_BIG1);
        e.op(I64_ADD);
        e.get(W1);
        e.op(I64_ADD);
        e.tee(hi);
        e.get(Y0);
        e.op(I64_ADD);
        e.set(tmp);
        choose64(e, tmp, Y1, X0);
        big_sigma64(e, tmp, SHA512_SIGMA_BIG1);
        e.op(I64_ADD);
        e.get(W0);
        e.op(I64_ADD);
    } else {
        majority64(e, X0, Y1, Y0);
        big_sigma64(e, Y0, SHA512_SIGMA_BIG0);
        e.op(I64_ADD);
        e.get(W1);
        e.op(I64_ADD);
        e.set(hi);
        majority64(e, hi, Y0, Y1);
        big_sigma64(e, hi, SHA512_SIGMA_BIG0);
        e.op(I64_ADD);
        e.get(W0);
        e.op(I64_ADD);
    }
    e.vop(I64X2_SPLAT);
    e.get(hi);
    e.vlane(I64X2_REPLACE_LANE, 1);
    slots::set_v(e, v.d);
}

pub fn sha512su0(e: &mut Emit<'_>, v: &V) {
    get(e, v.d);
    get(e, v.n);
    shuffle(e, &SHA512_SU0_SHUFFLE);
    e.set(LQ);
    get(e, v.d);
    sigma_vector(e, LQ, SHA512_SIGMA_SMALL0, true);
    e.vop(pick(&ADD, SIZE_D));
    slots::set_v(e, v.d);
}

pub fn sha512su1(e: &mut Emit<'_>, v: &V) {
    let add = pick(&ADD, SIZE_D);
    get(e, v.n);
    e.set(LQ);
    get(e, v.d);
    sigma_vector(e, LQ, SHA512_SIGMA_SMALL1, true);
    e.vop(add);
    get(e, v.m);
    e.vop(add);
    slots::set_v(e, v.d);
}
