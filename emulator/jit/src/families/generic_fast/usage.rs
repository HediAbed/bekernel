use kwemu_state::frame::{FIRST_VECTOR_SLOT, ZR_SLOT};

use super::{Fast, Kind};
use crate::usage::{Use, rd, wr};

const HALVES_PER_VECTOR: u8 = 2;

const ZR_REGISTER: u8 = 31;

#[must_use]
pub const fn general(register: u8) -> u8 {
    if register == ZR_REGISTER { ZR_SLOT } else { register }
}

#[must_use]
pub const fn low_half(register: u8) -> u8 {
    FIRST_VECTOR_SLOT.wrapping_add(HALVES_PER_VECTOR.wrapping_mul(register))
}

#[must_use]
pub fn usage(f: &Fast) -> Use {
    let (dst, src, other, acc) = (f.d, f.n, f.m, f.a);
    match f.kind {
        Kind::FromX | Kind::Dup | Kind::Cvtf => rd(general(src)).with(wr(low_half(dst))),
        Kind::ToX | Kind::Cvtz => rd(low_half(src)).with(wr(general(dst))),
        Kind::Ins64 => rd(general(src)).with(rd(low_half(dst))).with(wr(low_half(dst))),
        Kind::Movi | Kind::Fimm => wr(low_half(dst)),
        Kind::Logic | Kind::Farith | Kind::Fminmax => {
            rd(low_half(src)).with(rd(low_half(other))).with(wr(low_half(dst)))
        }
        Kind::MrsFp | Kind::MrsK => wr(general(dst)),
        Kind::MrsNzcv => wr(general(dst)).with(Use { flags_read: true, ..Use::default() }),
        Kind::Fcmp => {
            let second = if f.zero { Use::default() } else { rd(low_half(other)) };
            rd(low_half(src)).with(second).with(Use { flags_write: true, ..Use::default() })
        }
        Kind::Fmadd => {
            rd(low_half(src)).with(rd(low_half(other))).with(rd(low_half(acc))).with(wr(low_half(dst)))
        }
        Kind::Fsqrt | Kind::Fmov1 | Kind::Fcvt => rd(low_half(src)).with(wr(low_half(dst))),
        Kind::Fcsel => rd(low_half(src))
            .with(rd(low_half(other)))
            .with(wr(low_half(dst)))
            .with(Use { flags_read: true, ..Use::default() }),
    }
}
