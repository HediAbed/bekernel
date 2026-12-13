use kwemu_decode::{Kind, Op};
use kwemu_mmu::raw::{RawWords, WORDS_PER_SLOT};
use kwemu_mmu::types::{Block, Slot};
use kwemu_state::layout::values::{MAX_BLOCK, MAX_MEMBERS};

use super::program::{FLAG_MEM32, FLAG_SHARED, FLAG_SIMD, FLAG_TABLE, isa_of};
use super::rig::{FOLD_SEED, fold, use_word};
use crate::dispatch::{self, Generics};
use crate::emit::{BUF_SIZE, Emit};
use crate::families::branch;
use crate::member::{BodyError, emit_body, start};
use crate::region::Member;

pub const REACH_TARGETS: usize = crate::families::branch::TARGET_SLOTS;
pub const CASE_OPS: usize = MAX_BLOCK + 1;
pub const CASE_RAW_SLOTS: usize = MAX_BLOCK.div_ceil(WORDS_PER_SLOT);
pub const CASE_MEMBERS: usize = MAX_MEMBERS;
pub const NO_LIMIT: u64 = u64::MAX;
pub const BODY_WORDS: usize = 14;
pub const RESULT_OK: u64 = 0;
pub const RESULT_UNSUPPORTED: u64 = 1;
const PREFILL_BYTE: u8 = 1;
const BITS_BK: u64 = 1;
const BITS_CCMP: u64 = 2;
const BITS_SYNCED: u64 = 4;
const BITS_HEAD_DEAD: u64 = 8;
const BITS_DEF_SHIFT: u32 = 4;
const BITS_STALE_SHIFT: u32 = 8;
const WORD_CODE: usize = 0;
const WORD_POS: usize = 1;
pub const WORD_OK: usize = 2;
const WORD_NEST: usize = 3;
const WORD_TOP: usize = 4;
const WORD_LIMIT: usize = 5;
const WORD_DIGEST: usize = 6;
const WORD_KIND: usize = 7;
const WORD_BK: usize = 8;
const WORD_BITS: usize = 9;
const WORD_DEAD: usize = 10;
const WORD_LAST: usize = 11;
pub const WORD_DIRECT_HOPS: usize = 12;
pub const WORD_DISPATCHED_HOPS: usize = 13;

#[derive(Clone, Copy, Debug)]
pub struct CaseMember {
    pub index: u32,
    pub block: Block,
    pub ops: [Op; CASE_OPS],
    pub count: usize,
    pub raw: [Slot; CASE_RAW_SLOTS],
    pub raw_count: usize,
    pub after_call: bool,
}

impl CaseMember {
    #[must_use]
    pub fn new(index: u32, block: Block) -> Self {
        Self {
            index,
            block,
            ops: [Op::of(Kind::Nop); CASE_OPS],
            count: 0,
            raw: [Slot::default(); CASE_RAW_SLOTS],
            raw_count: 0,
            after_call: false,
        }
    }

    pub fn push(&mut self, op: Op) {
        if let Some(cell) = self.ops.get_mut(self.count) {
            *cell = op;
            self.count += 1;
        }
    }

    #[must_use]
    pub fn ops(&self) -> &[Op] {
        self.ops.get(..self.count).unwrap_or_default()
    }

    #[must_use]
    pub fn raw_view(&self) -> RawWords<'_> {
        RawWords::new(&self.raw, self.raw_count).unwrap_or_default()
    }

    #[must_use]
    pub fn view(&self) -> Member<'_> {
        Member {
            index: self.index,
            block: self.block,
            ops: self.ops(),
            raw: self.raw_view(),
            after_call: self.after_call,
        }
    }

    #[must_use]
    pub const fn following_a_call(mut self) -> Self {
        self.after_call = true;
        self
    }

    pub fn seal(&mut self) {
        self.block.n = u16::try_from(self.count).unwrap_or(u16::MAX);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BlockCase {
    pub caps: u32,
    pub limit: u64,
    pub prefill: u64,
    pub count: usize,
    pub members: [CaseMember; CASE_MEMBERS],
}

impl BlockCase {
    #[must_use]
    #[expect(clippy::large_stack_arrays)]
    pub fn new(caps: u32) -> Self {
        let empty = CaseMember::new(0, Block::default());
        Self { caps, limit: NO_LIMIT, prefill: 0, count: 0, members: [empty; CASE_MEMBERS] }
    }

    pub fn push(&mut self, member: CaseMember) {
        if let Some(cell) = self.members.get_mut(self.count) {
            *cell = member;
            self.count += 1;
        }
    }

    #[must_use]
    pub fn live(&self) -> &[CaseMember] {
        self.members.get(..self.count).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Env {
    pub address: u64,
}

#[must_use]
pub fn generics_for(caps: u32, env: Env) -> Generics {
    Generics {
        table_ok: caps & FLAG_TABLE != 0,
        simd: caps & FLAG_SIMD != 0,
        address: env.address,
        isa: isa_of(caps),
    }
}

fn reach_digest(digest: u64, reach: &[Option<u64>; REACH_TARGETS]) -> u64 {
    let [first, second] = *reach;
    let present = u64::from(first.is_some()) | u64::from(second.is_some()) << 1;
    fold(fold(fold(digest, first.unwrap_or_default()), second.unwrap_or_default()), present)
}

fn case_digest(case: &BlockCase, generics: &Generics) -> u64 {
    let mut digest = FOLD_SEED;
    for member in case.live() {
        for op in member.ops() {
            let used = dispatch::usage(generics, op);
            digest = fold(fold(digest, u64::from(dispatch::supported(generics, op))), use_word(used));
            digest = reach_digest(digest, &branch::targets(op, &member.block));
        }
    }
    digest
}

fn state_words(e: &Emit<'_>, code: u64, limit: usize, digest: u64) -> [u64; BODY_WORDS] {
    let x = e.x.alu;
    let bits = u64::from(x.bk.is_some()) * BITS_BK
        + u64::from(x.ccmp) * BITS_CCMP
        + u64::from(x.synced) * BITS_SYNCED
        + u64::from(x.head_dead) * BITS_HEAD_DEAD
        + (u64::from(x.def) << BITS_DEF_SHIFT)
        + (u64::from(e.x.stale) << BITS_STALE_SHIFT);
    let mut words = [0; BODY_WORDS];
    let values = [
        (WORD_CODE, code),
        (WORD_POS, e.pos as u64),
        (WORD_OK, u64::from(e.ok)),
        (WORD_NEST, u64::from(e.nest)),
        (WORD_TOP, u64::from(e.top)),
        (WORD_LIMIT, limit as u64),
        (WORD_DIGEST, digest),
        (WORD_KIND, u64::from(x.kind as u8)),
        (WORD_BK, x.bk.unwrap_or_default()),
        (WORD_BITS, bits),
        (WORD_DEAD, x.dead),
        (WORD_LAST, x.last),
        (WORD_DIRECT_HOPS, u64::from(e.x.direct_hops)),
        (WORD_DISPATCHED_HOPS, u64::from(e.x.dispatched_hops)),
    ];
    for (index, value) in values {
        if let Some(cell) = words.get_mut(index) {
            *cell = value;
        }
    }
    words
}

fn views<'a>(case: &'a BlockCase, out: &'a mut [Member<'a>; CASE_MEMBERS]) -> &'a [Member<'a>] {
    for (slot, member) in out.iter_mut().zip(case.live()) {
        *slot = member.view();
    }
    out.get(..case.count).unwrap_or_default()
}

pub fn run_body(buf: &mut [u8; BUF_SIZE], case: &BlockCase, env: Env) -> [u64; BODY_WORDS] {
    buf.fill(0);
    let generics = generics_for(case.caps, env);
    let digest = case_digest(case, &generics);
    let mut slots = [Member::empty(); CASE_MEMBERS];
    let members = views(case, &mut slots);
    let mut e = Emit::new(buf, case.caps & FLAG_MEM32 != 0);
    e.shared = case.caps & FLAG_SHARED != 0;
    e.table = case.caps & FLAG_TABLE != 0;
    e.simd = case.caps & FLAG_SIMD != 0;
    e.generics = generics;
    for _ in 0..case.prefill {
        e.op(PREFILL_BYTE);
    }
    let mut limit = usize::try_from(case.limit).unwrap_or(usize::MAX);
    let outcome =
        start(&e.generics, members, &mut limit).and_then(|prefix| emit_body(&mut e, members, prefix));
    match outcome {
        Ok(()) => state_words(&e, RESULT_OK, limit, digest),
        Err(BodyError::Unsupported) => state_words(&e, RESULT_UNSUPPORTED, limit, digest),
    }
}
