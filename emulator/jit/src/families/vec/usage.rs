use kwemu_state::frame::{FIRST_VECTOR_SLOT, ZR_SLOT};
use kwemu_state::isa::Isa;

use super::kind::{Kind, V};
use super::select::{
    MEM_NO_WRITEBACK, MEM_POST_REGISTER, PAIR_POST_INDEX, PAIR_PRE_INDEX, SHUF_VN_VM, SHUF_VN_VN,
    SHUF_VN_ZERO, TBX_KEEP,
};
use crate::usage::{Use, rd, wr};

const REGISTER_MASK: u8 = 31;
const SLOTS_PER_VECTOR: u8 = 2;
const GENERAL_ZERO_REGISTER: u8 = 31;

fn vr(register: u8) -> Use {
    rd(FIRST_VECTOR_SLOT.wrapping_add(SLOTS_PER_VECTOR.wrapping_mul(register & REGISTER_MASK)))
}

fn vw(register: u8) -> Use {
    wr(FIRST_VECTOR_SLOT.wrapping_add(SLOTS_PER_VECTOR.wrapping_mul(register & REGISTER_MASK)))
}

fn xs(register: u8) -> u8 {
    if register == GENERAL_ZERO_REGISTER { ZR_SLOT } else { register }
}

#[must_use]
pub fn usage(v: &V) -> Use {
    let nm = vr(v.n).with(vr(v.m));
    match v.k {
        Kind::Bin
        | Kind::Shlreg
        | Kind::Cmtst
        | Kind::Cmhu64
        | Kind::Pair
        | Kind::Pmull
        | Kind::FpBin
        | Kind::FpMinmax
        | Kind::FpCmp => nm.with(vw(v.d)),
        Kind::Un
        | Kind::Cmz
        | Kind::Shift
        | Kind::Shll
        | Kind::Across
        | Kind::Paird
        | Kind::Aesmc
        | Kind::Aesimc
        | Kind::Sha1h
        | Kind::FpSqrt
        | Kind::FpCmp0
        | Kind::FpCvtf
        | Kind::FpCvtz => vr(v.n).with(vw(v.d)),
        Kind::Sra
        | Kind::InsShift
        | Kind::Narrow
        | Kind::Aese
        | Kind::Aesd
        | Kind::Sha256su0
        | Kind::Sha1su1
        | Kind::Sha512su0 => vr(v.n).with(vr(v.d)).with(vw(v.d)),
        Kind::Bsl
        | Kind::Long
        | Kind::Mla
        | Kind::FpMla
        | Kind::Sha1c
        | Kind::Sha1p
        | Kind::Sha1m
        | Kind::Sha1su0
        | Kind::Sha256h
        | Kind::Sha256h2
        | Kind::Sha256su1
        | Kind::Sha512h
        | Kind::Sha512h2
        | Kind::Sha512su1 => nm.with(vr(v.d)).with(vw(v.d)),
        Kind::Shuf => shuffle(v, nm),
        Kind::Tbl => table(v),
        Kind::Immlog => vr(v.d).with(vw(v.d)),
        Kind::Smov => vr(v.n).with(wr(xs(v.d))),
        Kind::Insx => rd(xs(v.n)).with(vr(v.d)).with(vw(v.d)),
        Kind::Ldpv | Kind::Stpv => pair(v),
        Kind::Ld1 | Kind::St1 | Kind::Ld1s | Kind::St1s | Kind::Ld1r => structure(v),
    }
}

fn shuffle(v: &V, nm: Use) -> Use {
    let sources = match v.x {
        SHUF_VN_VM => nm,
        SHUF_VN_VN | SHUF_VN_ZERO => vr(v.n),
        _ => vr(v.n).with(vr(v.d)),
    };
    sources.with(vw(v.d))
}

fn table(v: &V) -> Use {
    let mut u = vr(v.m).with(vw(v.d));
    if v.x == TBX_KEEP {
        u = u.with(vr(v.d));
    }
    let mut j = 0;
    while j < v.sh {
        u = u.with(vr(v.n.wrapping_add(j)));
        j = j.wrapping_add(1);
    }
    u
}

fn pair(v: &V) -> Use {
    let mut u = rd(v.n);
    if v.x == PAIR_POST_INDEX || v.x == PAIR_PRE_INDEX {
        u = u.with(wr(v.n));
    }
    u.with(if v.k == Kind::Ldpv { vw(v.d).with(vw(v.m)) } else { vr(v.d).with(vr(v.m)) })
}

fn structure(v: &V) -> Use {
    let mut u = rd(v.n);
    if v.x != MEM_NO_WRITEBACK {
        u = u.with(wr(v.n));
    }
    if v.x == MEM_POST_REGISTER {
        u = u.with(rd(v.m));
    }
    let loads = v.k == Kind::Ld1 || v.k == Kind::Ld1r;
    let mut j = 0;
    while j < v.sh {
        let register = v.d.wrapping_add(j);
        u = u.with(if loads { vw(register) } else { vr(register) });
        j = j.wrapping_add(1);
    }
    if v.k == Kind::Ld1s {
        u = u.with(vr(v.d)).with(vw(v.d));
    }
    u
}

#[must_use]
pub fn enabled(simd: bool, isa: Isa, v: &V) -> bool {
    if !simd {
        return false;
    }
    match v.feat {
        None => true,
        Some(feature) => isa.has(feature),
    }
}
