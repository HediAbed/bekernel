use kwemu_decode::Op;

use super::program::{FLAG_MEM32, FLAG_SHARED, FLAG_SIMD, FLAG_TABLE, isa_of};
use super::rig::{FOLD_SEED, fold, use_word};
use crate::dispatch::{self, Generics};
use crate::emit::{BUF_SIZE, Emit};
use crate::flags::exact_now;
use crate::locals::L_JL;
use crate::region::Region;
use crate::usage::At;
use crate::wasm::{BLOCK, BR, I32_OR, I64_LT_U, I64_SUB, IF, LOOP, VOID_T};
use kwemu_mmu::types::Block;

pub const MEMBER_WORDS: usize = 12;
pub const NO_INDEX: u64 = u64::MAX;
pub const CODE_DONE: u64 = 64;
pub const CODE_DONE_STOP: u64 = 66;
const PREFILL_BYTE: u8 = 1;
const INSTRUCTION_BYTES: u64 = 4;
const LOOP_DEPTH: u32 = 2;
const BITS_BK: u64 = 1;
const BITS_CCMP: u64 = 2;
const BITS_SYNCED: u64 = 4;
const BITS_HEAD_DEAD: u64 = 8;
const BITS_DEF_SHIFT: u32 = 4;
const WORD_POS: usize = 0;
const WORD_OK: usize = 1;
const WORD_NEST: usize = 2;
const WORD_TOP: usize = 3;
const WORD_DIGEST: usize = 4;
const WORD_PREFIX: usize = 5;
const WORD_KIND: usize = 6;
const WORD_BK: usize = 7;
const WORD_BITS: usize = 8;
const WORD_DEAD: usize = 9;
const WORD_LAST: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemberSpec {
    pub caps: u32,
    pub limit: u64,
    pub pc: u64,
    pub self_loop: bool,
    pub in_region: bool,
    pub exact_at: u64,
    pub prefill: u64,
    pub address: u64,
}

impl MemberSpec {
    #[must_use]
    pub const fn plain(caps: u32) -> Self {
        Self {
            caps,
            limit: NO_INDEX,
            pc: 0,
            self_loop: false,
            in_region: false,
            exact_at: NO_INDEX,
            prefill: 0,
            address: 0,
        }
    }
}

fn member_generics(spec: &MemberSpec) -> Generics {
    Generics {
        table_ok: spec.caps & FLAG_TABLE != 0,
        simd: spec.caps & FLAG_SIMD != 0,
        address: spec.address,
        isa: isa_of(spec.caps),
    }
}

fn supported_op(g: &Generics, op: &Op) -> bool {
    dispatch::supported(g, op)
}

fn digest_ops(g: &Generics, ops: &[Op]) -> u64 {
    let mut digest = FOLD_SEED;
    for op in ops {
        let usage = dispatch::usage(g, op);
        digest = fold(fold(digest, u64::from(supported_op(g, op))), use_word(usage));
    }
    digest
}

fn prefix_length(g: &Generics, ops: &[Op], limit: u64) -> usize {
    let mut prefix = 0;
    while prefix < ops.len()
        && (prefix as u64) < limit
        && ops.get(prefix).is_some_and(|op| supported_op(g, op))
    {
        prefix += 1;
    }
    prefix
}

fn back_edge(e: &mut Emit<'_>, ninsn: u64, start_pc: u64) {
    e.irq_word();
    e.get(L_JL);
    e.k64(ninsn);
    e.op(I64_LT_U);
    e.op(I32_OR);
    e.open(IF, VOID_T);
    e.exit(start_pc, CODE_DONE_STOP);
    e.br_exit();
    e.close();
    e.get(L_JL);
    e.k64(ninsn);
    e.op(I64_SUB);
    e.set(L_JL);
    dispatch::sync_head(e);
    e.op(BR);
    e.uleb(u64::from(e.nest.wrapping_sub(LOOP_DEPTH)));
}

fn emit_body(e: &mut Emit<'_>, ops: &[Op], prefix: usize, spec: &MemberSpec, self_loop: bool) {
    let block = Block::default();
    let mut pc = spec.pc;
    for (k, op) in ops.iter().take(prefix).enumerate() {
        let at = At { k, pc, b: &block, word: 0, self_loop };
        dispatch::emit_op(e, op, &at);
        if k as u64 == spec.exact_at {
            exact_now(e);
        }
        pc = pc.wrapping_add(INSTRUCTION_BYTES);
    }
    if prefix < ops.len() {
        e.hand_back(prefix, pc);
    } else if self_loop && e.rg.is_none() {
        back_edge(e, ops.len() as u64, spec.pc);
    } else {
        e.exit(pc, CODE_DONE);
        e.br_exit();
    }
}

fn state_words(e: &Emit<'_>, digest: u64, prefix: usize) -> [u64; MEMBER_WORDS] {
    let x = e.x.alu;
    let bits = u64::from(x.bk.is_some()) * BITS_BK
        + u64::from(x.ccmp) * BITS_CCMP
        + u64::from(x.synced) * BITS_SYNCED
        + u64::from(x.head_dead) * BITS_HEAD_DEAD
        + (u64::from(x.def) << BITS_DEF_SHIFT);
    let mut words = [0; MEMBER_WORDS];
    let values = [
        (WORD_POS, e.pos as u64),
        (WORD_OK, u64::from(e.ok)),
        (WORD_NEST, u64::from(e.nest)),
        (WORD_TOP, u64::from(e.top)),
        (WORD_DIGEST, digest),
        (WORD_PREFIX, prefix as u64),
        (WORD_KIND, u64::from(x.kind as u8)),
        (WORD_BK, x.bk.unwrap_or_default()),
        (WORD_BITS, bits),
        (WORD_DEAD, x.dead),
        (WORD_LAST, x.last),
    ];
    for (index, value) in values {
        if let Some(cell) = words.get_mut(index) {
            *cell = value;
        }
    }
    words
}

pub fn run_member(buf: &mut [u8; BUF_SIZE], spec: &MemberSpec, ops: &[Op]) -> [u64; MEMBER_WORDS] {
    buf.fill(0);
    let mut e = Emit::new(buf, spec.caps & FLAG_MEM32 != 0);
    e.shared = spec.caps & FLAG_SHARED != 0;
    e.table = spec.caps & FLAG_TABLE != 0;
    e.simd = spec.caps & FLAG_SIMD != 0;
    let generics = member_generics(spec);
    e.generics = generics;
    e.rg = spec.in_region.then(|| Region::new(&[]));
    let digest = digest_ops(&generics, ops);
    let prefix = prefix_length(&generics, ops, spec.limit);
    let self_loop = spec.self_loop && prefix == ops.len();
    for _ in 0..spec.prefill {
        e.op(PREFILL_BYTE);
    }
    dispatch::begin_member(&mut e, ops.get(..prefix).unwrap_or_default());
    e.open(BLOCK, VOID_T);
    if self_loop {
        e.open(LOOP, VOID_T);
    }
    emit_body(&mut e, ops, prefix, spec, self_loop);
    if self_loop {
        e.close();
    }
    e.close();
    state_words(&e, digest, prefix)
}
