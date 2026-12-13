use kwemu_decode::{Kind, Op};
use kwemu_mmu::types::Block;

use crate::control::{CODE_DONE, CODE_SIDE};
use crate::dispatch;
use crate::emit::Emit;
use crate::flags::cond;
use crate::locals::{L_CODE, L_NPC};
use crate::placement::Placement;
use crate::region::Region;
use crate::slots;
use crate::usage::{At, Use, rd, wr};
use crate::wasm::{I32_EQZ, I32_WRAP, I64_AND, I64_EQZ, IF, SELECT, VOID_T};

const LINK_REGISTER: u8 = 30;
const PAGE_OFFSET_MASK: u64 = 0xfff;
const HIGH_BYTE_SHIFT: u32 = 8;
const W_FORM_BITS: u8 = 32;
const BIT_INDEX_MASK: u8 = 63;

#[must_use]
pub const fn supported(op: &Op) -> bool {
    matches!(
        op.kind,
        Kind::BcondX
            | Kind::CbzX
            | Kind::TbzX
            | Kind::BF
            | Kind::BlF
            | Kind::Bcond
            | Kind::Cbz
            | Kind::Tbz
            | Kind::B
            | Kind::Bl
            | Kind::Br
            | Kind::Blr
            | Kind::Goto
    )
}

#[must_use]
pub fn usage(op: &Op) -> Use {
    match op.kind {
        Kind::BcondX | Kind::Bcond => Use { flags_read: true, ..Use::default() },
        Kind::CbzX | Kind::TbzX | Kind::Cbz | Kind::Tbz => rd(op.a),
        Kind::BlF | Kind::Bl => wr(LINK_REGISTER),
        Kind::Br => rd(op.b),
        Kind::Blr => rd(op.b).with(wr(LINK_REGISTER)),
        _ => Use::default(),
    }
}

fn link(op: &Op) -> u64 {
    (op.imm & !PAGE_OFFSET_MASK).wrapping_add(u64::from(op.d) | u64::from(op.e) << HIGH_BYTE_SHIFT)
}

const fn mask(op: &Op) -> u16 {
    u16::from_le_bytes([op.d, op.e])
}

fn taken(e: &mut Emit<'_>, op: &Op) {
    match op.kind {
        Kind::Bcond | Kind::BcondX => cond(e, mask(op)),
        Kind::Cbz | Kind::CbzX => {
            slots::get(e, op.a);
            if op.e == W_FORM_BITS {
                e.op(I32_WRAP);
                e.op(I32_EQZ);
            } else {
                e.op(I64_EQZ);
            }
            if op.d != 0 {
                e.op(I32_EQZ);
            }
        }
        Kind::Tbz | Kind::TbzX => {
            slots::get(e, op.a);
            e.k64(1_u64 << (op.d & BIT_INDEX_MASK));
            e.op(I64_AND);
            e.op(I64_EQZ);
            if op.e != 0 {
                e.op(I32_EQZ);
            }
        }
        _ => {}
    }
}

fn side_exit(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    taken(e, op);
    e.open(IF, VOID_T);
    if e.rg.is_some() {
        e.region_side(op.imm, at.k, at.b);
    } else {
        e.exit(op.imm, CODE_SIDE + at.k as u64);
        e.br_exit();
    }
    e.close();
}

fn leave(e: &mut Emit<'_>, pc: u64) {
    match e.rg.and_then(|rg| rg.member_at(pc)) {
        Some(member) => e.to_member(member),
        None => e.exit(pc, CODE_DONE),
    }
}

fn not_taken(e: &mut Emit<'_>, op: &Op) {
    taken(e, op);
    e.op(I32_EQZ);
}

fn between_members(e: &mut Emit<'_>, op: &Op, cur: usize, (to_taken, to_fall): (usize, usize)) {
    if to_taken == cur + 1 {
        not_taken(e, op);
        e.open(IF, VOID_T);
        e.to_member(to_fall);
        e.close();
        e.to_member(to_taken);
    } else {
        taken(e, op);
        e.open(IF, VOID_T);
        e.to_member(to_taken);
        e.close();
        e.to_member(to_fall);
    }
}

fn static_terminator(e: &mut Emit<'_>, rg: &Region<'_>, op: &Op, at: &At<'_>) -> bool {
    match (rg.member_at(op.imm), rg.member_at(at.b.end_pc)) {
        (None, None) => return false,
        (Some(to_taken), Some(to_fall)) => {
            dispatch::sync(e);
            between_members(e, op, rg.cur, (to_taken, to_fall));
        }
        (Some(to_taken), None) => {
            dispatch::sync(e);
            taken(e, op);
            e.open(IF, VOID_T);
            e.to_member(to_taken);
            e.close();
            e.exit(at.b.end_pc, CODE_DONE);
        }
        (None, Some(to_fall)) => {
            dispatch::sync(e);
            not_taken(e, op);
            e.open(IF, VOID_T);
            e.to_member(to_fall);
            e.close();
            e.exit(op.imm, CODE_DONE);
        }
    }
    true
}

fn terminator(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    if at.self_loop {
        taken(e, op);
        e.open(IF, VOID_T);
        e.back_edge(at.b);
        e.close();
        leave(e, at.b.end_pc);
        return;
    }
    if let Some(rg) = e.rg
        && static_terminator(e, &rg, op, at)
    {
        return;
    }
    dispatch::sync(e);
    Placement::relative(e, op.imm);
    Placement::relative(e, at.b.end_pc);
    taken(e, op);
    e.op(SELECT);
    e.set(L_NPC);
    e.k64(CODE_DONE);
    e.set(L_CODE);
}

fn jump(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    if op.kind == Kind::Bl {
        Placement::pc(e, at.b.end_pc);
        slots::set(e, LINK_REGISTER);
    }
    if at.self_loop {
        e.back_edge(at.b);
    } else {
        leave(e, op.imm);
    }
}

fn indirect_jump(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    dispatch::sync(e);
    slots::get(e, op.b);
    e.placement.to_relative(e);
    e.set(L_NPC);
    if op.kind == Kind::Blr {
        Placement::pc(e, at.b.end_pc);
        slots::set(e, LINK_REGISTER);
    }
    e.k64(CODE_DONE);
    e.set(L_CODE);
}

pub fn emit(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    match op.kind {
        Kind::BcondX | Kind::CbzX | Kind::TbzX => side_exit(e, op, at),
        Kind::Bcond | Kind::Cbz | Kind::Tbz => terminator(e, op, at),
        Kind::BlF => {
            Placement::pc(e, link(op));
            slots::set(e, LINK_REGISTER);
        }
        Kind::B | Kind::Bl | Kind::Goto => jump(e, op, at),
        Kind::Br | Kind::Blr => indirect_jump(e, op, at),
        _ => {}
    }
}

#[must_use]
pub fn self_loop(last: &Op, b: &Block) -> bool {
    matches!(last.kind, Kind::Bcond | Kind::Cbz | Kind::Tbz | Kind::B | Kind::Bl | Kind::Goto)
        && last.imm == b.pc
}

pub const TARGET_SLOTS: usize = 2;

#[must_use]
pub fn targets(op: &Op, b: &Block) -> [Option<u64>; TARGET_SLOTS] {
    match op.kind {
        Kind::BcondX | Kind::CbzX | Kind::TbzX | Kind::B | Kind::Goto => [Some(op.imm), None],
        Kind::Bcond | Kind::Cbz | Kind::Tbz | Kind::Bl => [Some(op.imm), Some(b.end_pc)],
        Kind::BlF => [Some(link(op)), None],
        Kind::Blr => [Some(b.end_pc), None],
        _ => [None, None],
    }
}

#[must_use]
pub fn member_tail(e: &mut Emit<'_>, rg: &Region<'_>, b: &Block, last: &Op) -> bool {
    match last.kind {
        Kind::B | Kind::Bl | Kind::Goto => last.imm == b.pc || rg.member_at(last.imm).is_some(),
        Kind::Bcond | Kind::Cbz | Kind::Tbz => {
            rg.member_at(b.end_pc).is_some() && (last.imm == b.pc || rg.member_at(last.imm).is_some())
        }
        Kind::Br | Kind::Blr => {
            let returns = last.is_return();
            for (t, member) in rg.members.iter().enumerate() {
                if !returns || member.after_call {
                    e.target_if(t);
                }
            }
            false
        }
        _ => false,
    }
}
