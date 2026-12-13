use std::vec::Vec;

use kwemu_decode::{Kind, Op, SMP, decode};
use kwemu_frozen::{Digest, Random, assert_frozen};
use kwemu_mmu::raw::RawWords;
use kwemu_state::isa::IMPLEMENTED;
use kwemu_state::isa::Isa;

use super::fresh;
use crate::dispatch::{Generics, supported};
use crate::module::{
    CAP_AVAILABLE, CAP_EAGER, CAP_MEM32, CAP_SHARED, CAP_SIMD, CAP_TABLE, Form, ModuleError, emit_module,
};
use crate::region::Member;
use crate::test_support::block_ops::{bcond, cbz, indirect, jump, make_member, tbz};

const SEED: u64 = 0x9e37_79b9_7f4a_7c15;
const MODULES: u64 = 100_000;
const MAX_BODY_OPS: u64 = 40;
const MAX_REGION_MEMBERS: u64 = 6;
const WORD_TRIES: u64 = 64;
const WORD_SHIFT: u32 = 32;
const FUNCTION_TABLE_INDEX: u64 = 0x7e57;
const REGION_BASE: u64 = 0x4000_0000;
const MEMBER_STRIDE: u64 = 0x1000;
const CAPS: [u32; 6] = [CAP_AVAILABLE, CAP_MEM32, CAP_EAGER, CAP_SHARED, CAP_TABLE, CAP_SIMD];
const CONDITION_MASK_LIMIT: u64 = 0x3fff;
const TERMINATORS: u64 = 7;
const REGISTERS: u64 = 31;
const BITS: u64 = 64;
const NON_ZERO_ONE_IN: u64 = 2;
const FROZEN_EMITTER: u64 = 0x678d_6c96_2c2d_3ccb;

fn is_branch(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Bcond
            | Kind::Cbz
            | Kind::Tbz
            | Kind::B
            | Kind::Bl
            | Kind::Br
            | Kind::Blr
            | Kind::BF
            | Kind::BlF
            | Kind::BcondX
            | Kind::CbzX
            | Kind::TbzX
            | Kind::Goto
    )
}

fn body_op(random: &mut Random, generics: &Generics) -> Option<Op> {
    for _ in 0..WORD_TRIES {
        let word = u32::try_from(random.next() >> WORD_SHIFT).unwrap_or_default();
        let op = decode(word, REGION_BASE, SMP).op;
        if !is_branch(op.kind) && supported(generics, &op) {
            return Some(op);
        }
    }
    None
}

fn terminator(random: &mut Random, targets: &[u64]) -> Op {
    let target = targets[random.index(targets.len())];
    let register = u8::try_from(random.below(REGISTERS)).unwrap_or_default();
    match random.below(TERMINATORS) {
        0 => jump(Kind::B, target),
        1 => jump(Kind::Bl, target),
        2 => bcond(u16::try_from(random.below(CONDITION_MASK_LIMIT)).unwrap_or_default(), target),
        3 => cbz(register, random.below(2) == 0, random.below(NON_ZERO_ONE_IN) == 0, target),
        4 => {
            tbz(register, u8::try_from(random.below(BITS)).unwrap_or_default(), random.below(2) == 0, target)
        }
        5 => indirect(Kind::Br, register),
        _ => indirect(Kind::Blr, register),
    }
}

fn block_ops(random: &mut Random, generics: &Generics, targets: &[u64]) -> Vec<Op> {
    let mut ops = Vec::new();
    for _ in 0..=random.below(MAX_BODY_OPS) {
        if let Some(op) = body_op(random, generics) {
            ops.push(op);
        }
    }
    ops.push(terminator(random, targets));
    ops
}

fn caps_of(random: &mut Random) -> u32 {
    CAPS.iter().filter(|_| random.below(2) == 0).fold(0, |caps, cap| caps | cap)
}

fn push_emission(digest: &mut Digest, caps: u32, members: &[Member<'_>], generics: Generics) {
    let mut buffer = fresh();
    let mut limit = usize::MAX;
    match emit_module(&mut buffer, caps, generics, members, Form::Absolute, &mut limit) {
        Ok(emitted) => {
            digest.push(1);
            digest.push(emitted.length as u64);
            digest.push(limit as u64);
            digest.push_bytes(&buffer[..emitted.length]);
        }
        Err(error) => {
            digest.push(0);
            digest.push(match error {
                ModuleError::Unsupported => 1,
                ModuleError::NoRawWords => 2,
                ModuleError::Overflow => 3,
            });
            digest.push(limit as u64);
        }
    }
}

#[test]
fn generated_blocks_and_regions_still_emit_the_same_bytes() {
    let mut random = Random::new(SEED);
    let mut digest = Digest::new();
    for _ in 0..MODULES {
        let caps = caps_of(&mut random);
        let table = caps & CAP_AVAILABLE != 0 && caps & CAP_TABLE != 0;
        let generics = Generics {
            simd: caps & CAP_SIMD != 0,
            table_ok: table,
            address: FUNCTION_TABLE_INDEX,
            isa: Isa(IMPLEMENTED),
        };
        let count = 1 + random.below(MAX_REGION_MEMBERS);
        let pcs: Vec<u64> = (0..count).map(|slot| REGION_BASE + slot * MEMBER_STRIDE).collect();
        let bodies: Vec<Vec<Op>> = pcs.iter().map(|_| block_ops(&mut random, &generics, &pcs)).collect();
        let made: Vec<_> = bodies
            .iter()
            .zip(&pcs)
            .enumerate()
            .map(|(slot, (ops, pc))| make_member(u32::try_from(slot).unwrap_or_default(), *pc, ops))
            .collect();
        let members: Vec<Member<'_>> = made
            .iter()
            .zip(&bodies)
            .enumerate()
            .map(|(slot, (member, ops))| Member {
                index: u32::try_from(slot).unwrap_or_default(),
                block: member.block,
                ops,
                raw: RawWords::default(),
                after_call: false,
            })
            .collect();
        digest.push(u64::from(caps));
        digest.push(count);
        push_emission(&mut digest, caps, &members, generics);
    }
    assert_frozen("jit emitter", digest.finish(), FROZEN_EMITTER);
}
