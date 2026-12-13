use kwemu_decode::Op;
use kwemu_mmu::raw::RawWords;
use kwemu_mmu::types::Block;

use crate::control::{CODE_DONE_SIDE, CODE_DONE_STOP};
use crate::dispatch;
use crate::emit::Emit;
use crate::locals::{L_JL, L_NEXT, L_NPC};
use crate::placement::Placement;
use crate::prologue::poll;
use crate::wasm::{BR, I32_OR, I64_ADD, I64_EQ, I64_LT_U, I64_SUB, IF, VOID_T};

pub const ENTRIES_PER_MEMBER: usize = 2;
const LOOP_NEST_BACK: u32 = 2;

#[derive(Clone, Copy, Debug)]
pub struct Member<'a> {
    pub index: u32,
    pub block: Block,
    pub ops: &'a [Op],
    pub raw: RawWords<'a>,
    pub after_call: bool,
}

impl Member<'_> {
    #[must_use]
    pub fn empty() -> Self {
        Self { index: 0, block: Block::default(), ops: &[], raw: RawWords::default(), after_call: false }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Region<'a> {
    pub members: &'a [Member<'a>],
    pub cur: usize,
    pub dispatch_nest: u32,
    pub member_nest: u32,
}

impl<'a> Region<'a> {
    #[must_use]
    pub const fn new(members: &'a [Member<'a>]) -> Self {
        Self { members, cur: 0, dispatch_nest: 0, member_nest: 0 }
    }

    #[must_use]
    pub const fn n(&self) -> usize {
        self.members.len()
    }

    #[must_use]
    pub fn forward_nest(&self, target: usize) -> u32 {
        let open = ENTRIES_PER_MEMBER * self.n().saturating_sub(target);
        self.dispatch_nest.wrapping_add(u32::try_from(open).unwrap_or(u32::MAX))
    }

    #[must_use]
    pub fn block(&self, member: usize) -> Block {
        self.members.get(member).map_or_else(Block::default, |m| m.block)
    }

    #[must_use]
    pub fn member_at(&self, pc: u64) -> Option<usize> {
        self.members.iter().position(|m| m.block.pc == pc)
    }
}

impl Emit<'_> {
    pub fn back_edge(&mut self, b: &Block) {
        if let Some(rg) = self.rg {
            return self.to_member(rg.cur);
        }
        self.charge_or_stop(b);
        dispatch::sync_head(self);
        self.op(BR);
        self.uleb(u64::from(self.nest.wrapping_sub(LOOP_NEST_BACK)));
    }

    pub fn target_if(&mut self, t: usize) {
        let Some(rg) = self.rg else {
            return;
        };
        self.get(L_NPC);
        Placement::relative(self, rg.block(t).pc);
        self.op(I64_EQ);
        self.open(IF, VOID_T);
        self.to_member(t);
        self.close();
    }

    pub fn to_member(&mut self, t: usize) {
        let Some(rg) = self.rg else {
            return;
        };
        if t == rg.cur {
            self.charge_or_stop(&rg.block(t));
            dispatch::sync_head(self);
            self.op(BR);
            self.uleb(u64::from(self.nest.wrapping_sub(rg.member_nest)));
            return;
        }
        dispatch::sync(self);
        if t > rg.cur {
            self.x.direct_hops = self.x.direct_hops.saturating_add(1);
            self.op(BR);
            self.uleb(u64::from(self.nest.wrapping_sub(rg.forward_nest(t))));
            return;
        }
        self.x.dispatched_hops = self.x.dispatched_hops.saturating_add(1);
        self.k64((ENTRIES_PER_MEMBER * t) as u64);
        self.set(L_NEXT);
        self.op(BR);
        self.uleb(u64::from(self.nest.wrapping_sub(rg.dispatch_nest)));
    }

    pub fn region_side(&mut self, pc: u64, k: usize, b: &Block) {
        let refund = u64::from(b.ninsn).wrapping_sub(k as u64 + 1);
        if refund > 0 {
            self.get(L_JL);
            self.k64(refund);
            self.op(I64_ADD);
            self.set(L_JL);
        }
        if let Some(t) = self.rg.and_then(|rg| rg.member_at(pc)) {
            return self.to_member(t);
        }
        self.exit(pc, CODE_DONE_SIDE);
        self.br_exit();
    }

    fn charge_or_stop(&mut self, b: &Block) {
        poll(self);
        self.get(L_JL);
        self.k64(u64::from(b.ninsn));
        self.op(I64_LT_U);
        self.op(I32_OR);
        self.open(IF, VOID_T);
        self.exit(b.pc, CODE_DONE_STOP);
        self.br_exit();
        self.close();
        self.get(L_JL);
        self.k64(u64::from(b.ninsn));
        self.op(I64_SUB);
        self.set(L_JL);
    }
}
