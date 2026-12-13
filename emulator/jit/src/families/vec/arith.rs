use super::common::pick;
use super::emit_util::{LQ, get, get_m, k128, shuffle};
use super::kind::V;
use super::opcode::{GE_S, GT_S, NE, NOT};
use super::select::{
    BSL_BIT, BSL_BSL, CMHU_HS, IMMLOG_BIC, SHIFT_ZERO_RESULT, SHUF_VD_VN, SHUF_VN_VM, SHUF_VN_VN, SIZE_D,
    SRI_BY_ELEMENT_SIZE,
};
use crate::emit::Emit;
use crate::simd::{V128_AND, V128_ANDNOT, V128_BITSELECT, V128_NOT, V128_OR, V128_XOR};
use crate::slots;

const SIGN_BIT: u64 = 1 << (u64::BITS - 1);

pub fn bin(e: &mut Emit<'_>, v: &V) {
    get(e, v.n);
    get_m(e, v);
    e.vop(v.code);
    slots::set_vq(e, v.d, v.q);
}

pub fn mla(e: &mut Emit<'_>, v: &V) {
    get(e, v.d);
    get(e, v.n);
    get_m(e, v);
    e.vop(v.code);
    e.vop(v.code2);
    slots::set_vq(e, v.d, v.q);
}

pub fn cmtst(e: &mut Emit<'_>, v: &V) {
    get(e, v.n);
    get(e, v.m);
    e.vop(V128_AND);
    k128(e, 0, 0);
    e.vop(pick(&NE, v.size));
    slots::set_vq(e, v.d, v.q);
}

pub fn cmhu64(e: &mut Emit<'_>, v: &V) {
    get(e, v.n);
    k128(e, SIGN_BIT, SIGN_BIT);
    e.vop(V128_XOR);
    get(e, v.m);
    k128(e, SIGN_BIT, SIGN_BIT);
    e.vop(V128_XOR);
    e.vop(if v.x == CMHU_HS { pick(&GE_S, SIZE_D) } else { pick(&GT_S, SIZE_D) });
    slots::set_vq(e, v.d, v.q);
}

pub fn bsl(e: &mut Emit<'_>, v: &V) {
    match v.x {
        BSL_BSL => {
            get(e, v.n);
            get(e, v.m);
            get(e, v.d);
        }
        BSL_BIT => {
            get(e, v.n);
            get(e, v.d);
            get(e, v.m);
        }
        _ => {
            get(e, v.d);
            get(e, v.n);
            get(e, v.m);
        }
    }
    e.vop(V128_BITSELECT);
    slots::set_vq(e, v.d, v.q);
}

pub fn un(e: &mut Emit<'_>, v: &V) {
    get(e, v.n);
    e.vop(if v.code == NOT { V128_NOT } else { v.code });
    slots::set_vq(e, v.d, v.q);
}

pub fn cmz(e: &mut Emit<'_>, v: &V) {
    get(e, v.n);
    k128(e, 0, 0);
    e.vop(v.code);
    slots::set_vq(e, v.d, v.q);
}

fn shift_by(e: &mut Emit<'_>, v: &V, code: u32) {
    if v.sh != 0 {
        e.k32(i32::from(v.sh));
        e.vop(code);
    }
}

pub fn shift(e: &mut Emit<'_>, v: &V) {
    if v.x == SHIFT_ZERO_RESULT {
        k128(e, 0, 0);
    } else {
        get(e, v.n);
        shift_by(e, v, v.code);
    }
    slots::set_vq(e, v.d, v.q);
}

pub fn sra(e: &mut Emit<'_>, v: &V) {
    get(e, v.d);
    if v.x != SHIFT_ZERO_RESULT {
        get(e, v.n);
        e.k32(i32::from(v.sh));
        e.vop(v.code);
        e.vop(v.code2);
    }
    slots::set_vq(e, v.d, v.q);
}

pub fn ins_shift(e: &mut Emit<'_>, v: &V) {
    if v.x == SRI_BY_ELEMENT_SIZE {
        get(e, v.d);
    } else {
        get(e, v.n);
        shift_by(e, v, v.code);
        get(e, v.d);
        k128(e, v.imm, v.imm);
        e.vop(V128_BITSELECT);
    }
    slots::set_vq(e, v.d, v.q);
}

pub fn shll(e: &mut Emit<'_>, v: &V) {
    get(e, v.n);
    e.vop(v.code);
    shift_by(e, v, v.code2);
    slots::set_v(e, v.d);
}

pub fn narrow(e: &mut Emit<'_>, v: &V) {
    get(e, v.n);
    shift_by(e, v, v.code);
    e.set(LQ);
    if v.q {
        get(e, v.d);
    } else {
        e.get(LQ);
    }
    e.get(LQ);
    shuffle(e, &v.idx);
    slots::set_vq(e, v.d, v.q);
}

pub fn shuf(e: &mut Emit<'_>, v: &V) {
    match v.x {
        SHUF_VN_VM => {
            get(e, v.n);
            get(e, v.m);
        }
        SHUF_VN_VN => {
            get(e, v.n);
            get(e, v.n);
        }
        SHUF_VD_VN => {
            get(e, v.d);
            get(e, v.n);
        }
        _ => {
            get(e, v.n);
            k128(e, 0, 0);
        }
    }
    shuffle(e, &v.idx);
    slots::set_vq(e, v.d, v.q);
}

pub fn immlog(e: &mut Emit<'_>, v: &V) {
    get(e, v.d);
    k128(e, v.imm, v.imm);
    e.vop(if v.x == IMMLOG_BIC { V128_ANDNOT } else { V128_OR });
    slots::set_vq(e, v.d, v.q);
}
