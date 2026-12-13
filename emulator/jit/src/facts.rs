use kwemu_state::layout::values::{MAX_MEMBERS, PAGE_SHIFT};

use crate::module::{CAP_MEM32, CAP_SHARED, CAP_SIMD, CAP_TABLE};
use crate::placement::Placement;
use crate::region::Member;

pub const EMITTER_CAPS: u32 = CAP_MEM32 | CAP_SHARED | CAP_TABLE | CAP_SIMD;
const PAGE_BYTES: u64 = 1 << PAGE_SHIFT;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemberFacts {
    pub page_offset: u64,
    pub pages_from_first: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnitFacts {
    pub caps: u32,
    pub isa_dependent: bool,
    pub count: usize,
    pub members: [MemberFacts; MAX_MEMBERS],
}

#[must_use]
pub fn unit_facts(caps: u32, members: &[Member<'_>]) -> UnitFacts {
    let mut facts = UnitFacts {
        caps: caps & EMITTER_CAPS,
        isa_dependent: members
            .iter()
            .any(|member| member.ops.iter().any(|op| op.kind == kwemu_decode::Kind::Generic)),
        count: members.len().min(MAX_MEMBERS),
        members: [MemberFacts::default(); MAX_MEMBERS],
    };
    let Some(first) = members.first() else {
        return facts;
    };
    let placement = Placement::page_relative(first.block.pc);
    for (cell, member) in facts.members.iter_mut().zip(members) {
        let distance = placement.page_distance(member.block.pc).cast_signed();
        *cell = MemberFacts {
            page_offset: member.block.pc % PAGE_BYTES,
            pages_from_first: distance / PAGE_BYTES.cast_signed(),
        };
    }
    facts
}
