use kwemu_decode::Op;
use kwemu_mmu::heat::SLOT_MASK;
use kwemu_mmu::types::{Block, REGION_MEMBERS};
use kwemu_state::frame::ZR_SLOT;
use kwemu_state::layout::values::MEMBER_SHIFT;

use crate::chain::ChainExit;
use crate::control::CODE_DONE_STOP;
use crate::dispatch::{self, Generics, next_pc, supported, usage};
use crate::emit::Emit;
use crate::families::branch;
use crate::kills::{Kills, entry_kills};
use crate::locals::{
    L_CODE, L_CPU, L_CUR, L_E, L_G, L_JL, L_MEMBER_ROW, L_NEXT, L_NPC, L_OP_ROW, L_T, L_TG, L_X,
};
use crate::offsets::{
    BLOCK_BIAS, BLOCK_BYTES, BLOCK_OP_OFF, BLOCK_STATE_OFF, BLOCK_TGEN_OFF, BLOCKS_OFF, JIT_CUR_OFF,
    JIT_MEMBER_OP_OFF, JIT_MEMBERS_OFF, MEMBER_ENTRY_BYTES, MEMBER_ROW_SHIFT, OP_ENTRY_BYTES, OP_ROW_SHIFT,
    XTLB_BYTES,
};
use crate::prologue::{emit_helpers, epilogue, locals, poll, prologue};
use crate::region::{ENTRIES_PER_MEMBER, Member, Region};
use crate::slots::{self, QWORD_ALIGNMENT};
use crate::usage::{At, Use};
use crate::wasm::{
    BLOCK, BR_TABLE, ELSE, END, I32_AND, I32_LOAD, I32_NE, I32_OR, I32_T, I32_WRAP, I64_ADD, I64_AND,
    I64_EQZ, I64_LOAD, I64_LOAD16_U, I64_LOAD32_U, I64_LT_U, I64_MUL, I64_NE, I64_OR, I64_SHL, I64_SHR_U,
    I64_STORE, I64_SUB, IF, LOOP, RETURN, VOID_T,
};

const WORD_ALIGNMENT: u8 = 2;
const HALF_ALIGNMENT: u8 = 1;
const MEMBER_INDEX_MASK: u64 = 0xff;
const MEMBER_DOUBLE_MASK: u64 = MEMBER_INDEX_MASK << 1;
const MEMBER_DOUBLE_SHIFT: u64 = MEMBER_SHIFT as u64 - 1;
const CODE_BITS: u64 = 8;
const EARLY_RESULT: u64 = 0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MemberRef {
    #[default]
    Fixed,
    Table,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockAddr {
    pub local: u32,
    pub offset: u64,
}

impl MemberRef {
    fn table_block(e: &mut Emit<'_>, number: usize) {
        e.get(L_MEMBER_ROW);
        e.addr();
        e.mem(I64_LOAD16_U, HALF_ALIGNMENT, JIT_MEMBERS_OFF + number as u64 * MEMBER_ENTRY_BYTES);
        e.k64(BLOCK_BYTES);
        e.op(I64_MUL);
        e.get(L_CPU);
        e.op(I64_ADD);
        e.k64(BLOCK_BIAS);
        e.op(I64_ADD);
    }

    pub fn enter_region(self, e: &mut Emit<'_>) {
        if self == Self::Fixed {
            return;
        }
        e.get(L_T);
        e.k64(u64::from(SLOT_MASK));
        e.op(I64_AND);
        e.tee(L_T);
        e.k64(MEMBER_ROW_SHIFT);
        e.op(I64_SHL);
        e.get(L_CPU);
        e.op(I64_ADD);
        e.set(L_MEMBER_ROW);
        e.get(L_T);
        e.k64(OP_ROW_SHIFT);
        e.op(I64_SHL);
        e.get(L_CPU);
        e.op(I64_ADD);
        e.set(L_OP_ROW);
    }

    pub fn set_current(self, e: &mut Emit<'_>, member: &Member<'_>) {
        match self {
            Self::Fixed => {
                e.get(L_CPU);
                e.k64(BLOCKS_OFF + u64::from(member.index) * BLOCK_BYTES);
                e.op(I64_ADD);
            }
            Self::Table => return,
        }
        e.set(L_CUR);
    }

    pub fn access(self, e: &mut Emit<'_>, number: usize, member: &Member<'_>) -> BlockAddr {
        match self {
            Self::Fixed => {
                BlockAddr { local: L_CPU, offset: BLOCKS_OFF + u64::from(member.index) * BLOCK_BYTES }
            }
            Self::Table => {
                Self::table_block(e, number);
                e.set(L_E);
                BlockAddr { local: L_E, offset: 0 }
            }
        }
    }

    pub fn expected_op(self, e: &mut Emit<'_>, number: usize, block: &Block) {
        match self {
            Self::Fixed => e.k32(block.op.cast_signed()),
            Self::Table => {
                e.get(L_OP_ROW);
                e.addr();
                e.mem(I32_LOAD, WORD_ALIGNMENT, JIT_MEMBER_OP_OFF + number as u64 * OP_ENTRY_BYTES);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyError {
    Unsupported,
}

fn translated_prefix(g: &Generics, ops: &[Op], limit: usize) -> usize {
    ops.iter().take(limit).take_while(|op| supported(g, op)).count()
}

#[must_use]
pub fn block_use(g: &Generics, ops: &[Op]) -> Use {
    let mut used = Use::default();
    for op in ops {
        used.add(usage(g, op));
    }
    used
}

fn region_use(g: &Generics, members: &[Member<'_>], used: &mut Use) {
    for member in members.iter().skip(1) {
        let prefix = translated_prefix(g, member.ops, usize::MAX);
        used.add(block_use(g, member.ops.get(..prefix).unwrap_or_default()));
    }
}

fn emit_ops(e: &mut Emit<'_>, member: &Member<'_>, prefix: usize, self_loop: bool) -> u64 {
    let mut pc = member.block.pc;
    for (k, op) in member.ops.iter().take(prefix).enumerate() {
        let at = At { k, pc, b: &member.block, word: member.raw.word(k), self_loop };
        dispatch::emit_op(e, op, &at);
        pc = next_pc(op, pc);
    }
    pc
}

fn closes_on_itself(ops: &[Op], prefix: usize, block: &Block) -> bool {
    prefix == ops.len() && ops.last().is_some_and(|last| branch::self_loop(last, block))
}

fn plain_body(e: &mut Emit<'_>, member: &Member<'_>, prefix: usize, self_loop: bool) {
    if self_loop {
        e.open(LOOP, VOID_T);
    }
    let pc = emit_ops(e, member, prefix, self_loop);
    if prefix < member.ops.len() {
        e.hand_back(prefix, pc);
    }
    if self_loop {
        e.close();
    }
}

fn set_cur(e: &mut Emit<'_>, index: usize) {
    if let Some(rg) = &mut e.rg {
        rg.cur = index;
    }
}

fn emit_member(e: &mut Emit<'_>, rg: &Region<'_>, index: usize) {
    let Some(member) = rg.members.get(index) else {
        return;
    };
    let ops = member.ops;
    let prefix = translated_prefix(&e.generics, ops, usize::MAX);
    set_cur(e, index);
    dispatch::begin_member(e, ops.get(..prefix).unwrap_or_default());
    let form = e.member_ref;
    form.set_current(e, member);
    e.open(LOOP, VOID_T);
    let nest = e.nest;
    if let Some(live) = &mut e.rg {
        live.member_nest = nest;
    }
    let self_loop = closes_on_itself(ops, prefix, &member.block);
    let pc = emit_ops(e, member, prefix, self_loop);
    match ops.last() {
        Some(last) if prefix == ops.len() => {
            let live = e.rg.unwrap_or(*rg);
            if !branch::member_tail(e, &live, &member.block, last) {
                e.br_exit();
            }
        }
        _ => e.hand_back(prefix, pc),
    }
    e.close();
}

fn checked_entry(e: &mut Emit<'_>, rg: &Region<'_>, index: usize) {
    let Some(member) = rg.members.get(index) else {
        return;
    };
    let b = member.block;
    let form = e.member_ref;
    dispatch::begin_checked_entry(e);
    poll(e);
    e.get(L_JL);
    e.k64(u64::from(b.ninsn));
    e.op(I64_LT_U);
    e.op(I32_OR);
    let at = form.access(e, index, member);
    e.get(at.local);
    e.addr();
    e.mem(I32_LOAD, WORD_ALIGNMENT, at.offset + BLOCK_OP_OFF);
    form.expected_op(e, index, &b);
    e.op(I32_NE);
    e.op(I32_OR);
    e.get(at.local);
    e.addr();
    e.mem(I64_LOAD, QWORD_ALIGNMENT, at.offset + BLOCK_TGEN_OFF);
    e.tee(L_TG);
    e.get(L_G);
    e.op(I64_NE);
    e.open(IF, I32_T);
    let placement = e.placement;
    let set = placement.exec_set(e, b.pc);
    e.get(L_TG);
    e.get(set.local);
    e.addr();
    e.mem(I64_LOAD, QWORD_ALIGNMENT, set.offset);
    e.op(I64_NE);
    e.get(L_TG);
    e.get(set.local);
    e.addr();
    e.mem(I64_LOAD, QWORD_ALIGNMENT, set.offset + XTLB_BYTES);
    e.op(I64_NE);
    e.op(I32_AND);
    e.op(ELSE);
    e.k32(0);
    e.close();
    e.op(I32_OR);
    e.open(IF, VOID_T);
    e.exit(b.pc, CODE_DONE_STOP);
    e.br_exit();
    e.close();
    e.get(L_JL);
    e.k64(u64::from(b.ninsn));
    e.op(I64_SUB);
    e.set(L_JL);
    e.get(L_TG);
    e.set(L_G);
    if form == MemberRef::Table {
        e.get(at.local);
        e.set(L_CUR);
    }
}

fn enter_region(e: &mut Emit<'_>, rg: &Region<'_>) {
    let (form, placement) = (e.member_ref, e.placement);
    form.enter_region(e);
    for (number, member) in rg.members.iter().enumerate() {
        let entry = (ENTRIES_PER_MEMBER * number + 1) as u64;
        placement.rebase_for_member(e, placement.page_distance(member.block.pc), entry);
    }
}

fn emit_members(e: &mut Emit<'_>, rg: &Region<'_>) {
    e.get(L_CPU);
    e.addr();
    e.mem(I64_LOAD, QWORD_ALIGNMENT, JIT_CUR_OFF);
    e.set(L_CUR);
    e.get(L_CUR);
    e.addr();
    e.mem(I64_LOAD, QWORD_ALIGNMENT, BLOCK_TGEN_OFF);
    e.set(L_G);
    e.get(L_CUR);
    e.addr();
    e.mem(I64_LOAD32_U, WORD_ALIGNMENT, BLOCK_STATE_OFF);
    if e.member_ref == MemberRef::Table {
        e.tee(L_T);
    }
    e.k64(MEMBER_DOUBLE_SHIFT);
    e.op(I64_SHR_U);
    e.k64(MEMBER_DOUBLE_MASK);
    e.op(I64_AND);
    e.k64(1);
    e.op(I64_OR);
    e.set(L_NEXT);
    enter_region(e, rg);
    e.open(LOOP, VOID_T);
    let nest = e.nest;
    if let Some(live) = &mut e.rg {
        live.dispatch_nest = nest;
    }
    let entries = ENTRIES_PER_MEMBER * rg.n();
    for _ in 0..entries {
        e.open(BLOCK, VOID_T);
    }
    e.get(L_NEXT);
    e.op(I32_WRAP);
    e.op(BR_TABLE);
    e.uleb(entries as u64);
    for index in 0..entries {
        e.uleb(index as u64);
    }
    e.uleb(entries as u64 - 1);
    for index in 0..rg.n() {
        let live = e.rg.unwrap_or(*rg);
        e.close();
        checked_entry(e, &live, index);
        e.close();
        emit_member(e, &live, index);
    }
    e.close();
}

fn region_exit(e: &mut Emit<'_>) {
    e.get(L_CPU);
    e.addr();
    e.get(L_CUR);
    e.mem(I64_STORE, QWORD_ALIGNMENT, JIT_CUR_OFF);
}

pub fn start(g: &Generics, members: &[Member<'_>], limit: &mut usize) -> Result<usize, BodyError> {
    let Some(first) = members.first() else {
        return Err(BodyError::Unsupported);
    };
    let prefix = translated_prefix(g, first.ops, *limit);
    if prefix == 0 {
        return Err(BodyError::Unsupported);
    }
    *limit = prefix;
    Ok(prefix)
}

pub(crate) fn chain_exit(members: &[Member<'_>], prefix: usize) -> ChainExit {
    let single = members.first().filter(|_| members.len() == 1);
    let looping = single.is_some_and(|member| closes_on_itself(member.ops, prefix, &member.block));
    ChainExit {
        side_ninsn: single.map(|member| u64::from(member.block.ninsn)),
        can_grow: members.len() < REGION_MEMBERS && !looping,
    }
}

pub fn emit_body<'a>(e: &mut Emit<'a>, members: &'a [Member<'a>], prefix: usize) -> Result<(), BodyError> {
    let Some(first) = members.first() else {
        return Err(BodyError::Unsupported);
    };
    let all = first.ops;
    let region = members.len() > 1;
    e.rg = region.then(|| Region::new(members));
    dispatch::begin_member(e, all.get(..prefix).unwrap_or_default());
    let translated = all.get(..prefix).unwrap_or_default();
    let mut used = block_use(&e.generics, translated);
    if region {
        region_use(&e.generics, members, &mut used);
    }
    let kills = if region { Kills::NONE } else { entry_kills(&e.generics, translated) };
    locals(e);
    e.get(L_CPU);
    e.op(I64_EQZ);
    e.open(IF, VOID_T);
    e.k64(EARLY_RESULT);
    e.op(RETURN);
    e.close();
    e.placement.load_base(e);
    e.usage = used;
    prologue(e, &used, kills);
    e.open(BLOCK, VOID_T);
    match e.rg {
        Some(rg) => emit_members(e, &rg),
        None => plain_body(e, first, prefix, closes_on_itself(all, prefix, &first.block)),
    }
    e.close();
    epilogue(e, &used);
    e.get(L_X);
    e.addr();
    e.get(L_NPC);
    e.placement.to_absolute(e);
    e.mem(I64_STORE, QWORD_ALIGNMENT, slots::off(ZR_SLOT));
    if region {
        region_exit(e);
    }
    if e.chain {
        e.chain_out(chain_exit(members, prefix));
    }
    e.get(L_JL);
    e.k64(CODE_BITS);
    e.op(I64_SHL);
    e.get(L_CODE);
    e.op(I64_OR);
    e.op(END);
    emit_helpers(e);
    Ok(())
}
