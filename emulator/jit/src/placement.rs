use kwemu_state::frame::ZR_SLOT;
use kwemu_state::layout::values::PAGE_SHIFT;

use crate::emit::Emit;
use crate::locals::{L_BASE, L_CPU, L_NEXT, L_T, L_X};
use crate::offsets::{TLB_X_OFF, XTLB_BYTES, XTLB_GEN_OFF, XTLB_SET_SHIFT, XTLB_SETS, XTLB_WAYS};
use crate::slots::{self, QWORD_ALIGNMENT};
use crate::wasm::{I64_ADD, I64_AND, I64_EQ, I64_LOAD, I64_SHL, I64_SHR_U, I64_SUB, SELECT};

const PAGE_SHIFT_BITS: u64 = PAGE_SHIFT as u64;
const PAGE_OFFSET_MASK: u64 = (1 << PAGE_SHIFT) - 1;
const SET_INDEX_MASK: u64 = XTLB_SETS - 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Placement {
    #[default]
    Absolute,
    PageRelative {
        origin: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExecSet {
    pub local: u32,
    pub offset: u64,
}

#[must_use]
pub const fn absolute_exec_set(pc: u64) -> u64 {
    TLB_X_OFF + XTLB_WAYS * ((pc >> PAGE_SHIFT_BITS) % XTLB_SETS) * XTLB_BYTES + XTLB_GEN_OFF
}

impl Placement {
    #[must_use]
    pub const fn page_relative(first_pc: u64) -> Self {
        Self::PageRelative { origin: first_pc & !PAGE_OFFSET_MASK }
    }

    #[must_use]
    pub const fn page_distance(self, pc: u64) -> u64 {
        match self {
            Self::Absolute => 0,
            Self::PageRelative { origin } => (pc & !PAGE_OFFSET_MASK).wrapping_sub(origin),
        }
    }

    pub fn pc(e: &mut Emit<'_>, pc: u64) {
        match e.placement {
            Placement::Absolute => e.k64(pc),
            Placement::PageRelative { origin } => {
                e.get(L_BASE);
                e.k64(pc.wrapping_sub(origin));
                e.op(I64_ADD);
            }
        }
    }

    pub fn relative(e: &mut Emit<'_>, pc: u64) {
        match e.placement {
            Placement::Absolute => e.k64(pc),
            Placement::PageRelative { origin } => e.k64(pc.wrapping_sub(origin)),
        }
    }

    pub fn to_relative(self, e: &mut Emit<'_>) {
        if self == Self::Absolute {
            return;
        }
        e.get(L_BASE);
        e.op(I64_SUB);
    }

    pub fn to_absolute(self, e: &mut Emit<'_>) {
        if self == Self::Absolute {
            return;
        }
        e.get(L_BASE);
        e.op(I64_ADD);
    }

    pub fn load_base(self, e: &mut Emit<'_>) {
        if self == Self::Absolute {
            return;
        }
        e.get(L_X);
        e.addr();
        e.mem(I64_LOAD, QWORD_ALIGNMENT, slots::off(ZR_SLOT));
        e.k64(!PAGE_OFFSET_MASK);
        e.op(I64_AND);
        e.set(L_BASE);
    }

    pub fn rebase_for_member(self, e: &mut Emit<'_>, distance: u64, entry: u64) {
        if self == Self::Absolute || distance == 0 {
            return;
        }
        e.get(L_BASE);
        e.k64(distance);
        e.op(I64_SUB);
        e.get(L_BASE);
        e.get(L_NEXT);
        e.k64(entry);
        e.op(I64_EQ);
        e.op(SELECT);
        e.set(L_BASE);
    }

    pub fn exec_set(self, e: &mut Emit<'_>, pc: u64) -> ExecSet {
        match self {
            Self::Absolute => ExecSet { local: L_CPU, offset: absolute_exec_set(pc) },
            Self::PageRelative { .. } => {
                e.get(L_BASE);
                let distance = self.page_distance(pc);
                if distance != 0 {
                    e.k64(distance);
                    e.op(I64_ADD);
                }
                e.k64(PAGE_SHIFT_BITS);
                e.op(I64_SHR_U);
                e.k64(SET_INDEX_MASK);
                e.op(I64_AND);
                e.k64(XTLB_SET_SHIFT);
                e.op(I64_SHL);
                e.get(L_CPU);
                e.op(I64_ADD);
                e.set(L_T);
                ExecSet { local: L_T, offset: TLB_X_OFF + XTLB_GEN_OFF }
            }
        }
    }
}
