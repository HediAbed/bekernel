mod decode;
mod emit;
mod fp;
mod usage;

pub use decode::decode;
pub use emit::emit;
pub use usage::{general, low_half, usage};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    ToX,
    FromX,
    Ins64,
    Movi,
    Logic,
    Dup,
    MrsFp,
    MrsNzcv,
    MrsK,
    Fcmp,
    Farith,
    Fsqrt,
    Fmov1,
    Fimm,
    Fcsel,
    Fminmax,
    Fmadd,
    Cvtf,
    Cvtz,
    Fcvt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fast {
    pub kind: Kind,
    pub d: u8,
    pub n: u8,
    pub m: u8,
    pub a: u8,
    pub h: u8,
    pub shift: u8,
    pub q: bool,
    pub zero: bool,
    pub op: u8,
    pub mask: u64,
    pub k: u64,
    pub raw: u32,
}

impl Fast {
    #[must_use]
    pub const fn of(kind: Kind) -> Self {
        Self {
            kind,
            d: 0,
            n: 0,
            m: 0,
            a: 0,
            h: 0,
            shift: 0,
            q: false,
            zero: false,
            op: 0,
            mask: 0,
            k: 0,
            raw: 0,
        }
    }
}
