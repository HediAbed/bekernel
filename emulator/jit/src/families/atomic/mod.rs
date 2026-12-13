mod access;
mod codes;
mod decode;
mod exclusive;
mod layout;
mod rmw;

use kwemu_exec::AtomicOperation;
use kwemu_state::frame::{SP_SLOT, ZR_SLOT};
use kwemu_state::isa::{Feature, Isa};

use crate::emit::Emit;
use crate::usage::{At, Use, rd, wr};

pub use decode::decode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum AtomicKind {
    Ldar,
    Stlr,
    Ldxr,
    Stxr,
    Ldop,
    Cas,
    Clrex,
    Dczva,
    Barrier,
    Isb,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Width {
    Byte,
    Half,
    Word,
    Double,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct A {
    pub kind: AtomicKind,
    pub size: Width,
    pub t: u8,
    pub n: u8,
    pub s: u8,
    pub op: AtomicOperation,
}

impl A {
    pub const DEFAULT_SOURCE: u8 = SP_SLOT;

    #[must_use]
    pub const fn new(kind: AtomicKind, size: Width, t: u8, n: u8) -> Self {
        Self { kind, size, t, n, s: Self::DEFAULT_SOURCE, op: AtomicOperation::Add }
    }

    #[must_use]
    pub const fn with_source(self, s: u8) -> Self {
        Self { s, ..self }
    }

    #[must_use]
    pub const fn with_operation(self, op: AtomicOperation) -> Self {
        Self { op, ..self }
    }
}

fn zero_for_stack(register: u8) -> u8 {
    if register == SP_SLOT { ZR_SLOT } else { register }
}

#[must_use]
pub fn enabled(isa: Isa, a: &A) -> bool {
    match a.kind {
        AtomicKind::Ldop | AtomicKind::Cas => isa.has(Feature::Lse),
        _ => true,
    }
}

#[must_use]
pub fn usage(a: &A) -> Use {
    let base = match a.kind {
        AtomicKind::Clrex | AtomicKind::Dczva | AtomicKind::Barrier | AtomicKind::Isb => Use::default(),
        _ => rd(a.n),
    };
    let t = zero_for_stack(a.t);
    let s = zero_for_stack(a.s);
    match a.kind {
        AtomicKind::Ldar | AtomicKind::Ldxr => base.with(wr(t)),
        AtomicKind::Stlr => base.with(rd(t)),
        AtomicKind::Stxr => base.with(rd(t)).with(wr(s)),
        AtomicKind::Ldop => base.with(rd(s)).with(wr(t)),
        AtomicKind::Cas => base.with(rd(s)).with(rd(t)).with(wr(s)),
        AtomicKind::Clrex | AtomicKind::Barrier | AtomicKind::Isb => Use::default(),
        AtomicKind::Dczva => rd(t),
    }
}

pub fn emit(e: &mut Emit<'_>, a: &A, at: &At<'_>) {
    match a.kind {
        AtomicKind::Isb => {}
        AtomicKind::Barrier => exclusive::barrier(e),
        AtomicKind::Clrex => exclusive::close_monitor(e),
        AtomicKind::Dczva => access::zero_block(e, a, at),
        AtomicKind::Ldar => access::load_acquire(e, a, at),
        AtomicKind::Stlr => access::store_release(e, a, at),
        AtomicKind::Ldxr => exclusive::load_exclusive(e, a, at),
        AtomicKind::Stxr => exclusive::store_exclusive(e, a, at),
        AtomicKind::Ldop => rmw::load_operate(e, a, at),
        AtomicKind::Cas => rmw::compare_swap(e, a, at),
    }
}
