#![expect(clippy::inline_always)]

use kwemu_decode::{Decoded, Kind, Op, SMP, decode};
use kwemu_mmu::raw::{RawWords, WORDS_PER_SLOT, raw_words, store_raw_words};
use kwemu_mmu::{Block, BlockHooks, Cpu, Host, Slot};
use kwemu_state::INSTRUCTION_BYTES;
use kwemu_state::layout::values::MAX_BLOCK as BLOCK_LIMIT;

use crate::addr::next_pc;
use crate::fields::PAGE_OFFSET_MASK;

pub const MAX_BLOCK: usize = BLOCK_LIMIT;
pub const MAX_SLOTS: usize = MAX_BLOCK + 1 + MAX_BLOCK / WORDS_PER_SLOT;
const CHUNK_SHIFT: u32 = 6;
const KEY_FIRST_MULTIPLIER: u64 = 0xff51_afd7_ed55_8ccd;
const KEY_SECOND_MULTIPLIER: u64 = 0xc4ce_b9fe_1a85_ec53;
const KEY_FOLD_SHIFT: u32 = 33;
const KEY_START: u64 = 0x9e37_79b9_7f4a_7c15;

#[derive(Clone, Copy, Debug)]
pub struct Shaped {
    pub op: Op,
    pub cur: u64,
    pub ended: bool,
}

#[must_use]
pub const fn check(pc: u64) -> bool {
    pc & (INSTRUCTION_BYTES - 1) == 0
}

#[inline(always)]
#[must_use]
pub const fn slot_of(op: &Op) -> Slot {
    Slot { lo: u64::from_le_bytes([op.kind as u8, op.a, op.b, op.c, op.d, op.e, op.f, op.g]), hi: op.imm }
}

#[must_use]
pub const fn side_exit(kind: Kind) -> Option<Kind> {
    match kind {
        Kind::Bcond => Some(Kind::BcondX),
        Kind::Cbz => Some(Kind::CbzX),
        Kind::Tbz => Some(Kind::TbzX),
        _ => None,
    }
}

#[inline(always)]
const fn follow(op: Op, next: u64, start: u64) -> Option<Op> {
    let target = op.imm;
    if target & !PAGE_OFFSET_MASK != start & !PAGE_OFFSET_MASK || target == start {
        return None;
    }
    if matches!(op.kind, Kind::Bl) {
        let [low, high, ..] = next.wrapping_sub(start & !PAGE_OFFSET_MASK).to_le_bytes();
        Some(Op { d: low, e: high, imm: target, ..Op::of(Kind::BlF) })
    } else {
        Some(Op { imm: target, ..Op::of(Kind::BF) })
    }
}

#[inline(always)]
#[must_use]
pub fn shape(word: u32, cur: u64, start: u64, extendable: bool) -> Shaped {
    let Decoded { mut op, ends } = decode(word, cur, SMP);
    let next = cur.wrapping_add(INSTRUCTION_BYTES);
    let mut after = next;
    let mut ended = ends;
    if ends && extendable {
        if let Some(side) = side_exit(op.kind) {
            if op.imm != start {
                op.kind = side;
                ended = false;
            }
        } else if matches!(op.kind, Kind::B | Kind::Bl)
            && let Some(followed) = follow(op, next, start)
        {
            op = followed;
            after = followed.imm;
            ended = false;
        }
    }
    Shaped { op, cur: after, ended }
}

#[inline(always)]
#[must_use]
pub const fn continues_past(cur: u64, start: u64) -> bool {
    cur & PAGE_OFFSET_MASK != 0 && cur & !PAGE_OFFSET_MASK == start & !PAGE_OFFSET_MASK
}

#[inline(always)]
#[must_use]
pub const fn goto_op(cur: u64) -> Op {
    Op { imm: cur, ..Op::of(Kind::Goto) }
}

#[inline(always)]
#[must_use]
pub fn first_op(cpu: &Cpu, block: &Block) -> usize {
    cpu.front.op_index(u64::from(block.op))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyConfig {
    pub smp: bool,
    pub decoder_version: u32,
}

const fn absorb(state: u64, value: u64) -> u64 {
    let mixed = (state ^ value).wrapping_mul(KEY_FIRST_MULTIPLIER);
    (mixed ^ (mixed >> KEY_FOLD_SHIFT)).wrapping_mul(KEY_SECOND_MULTIPLIER)
}

#[must_use]
pub fn block_key(words: &RawWords<'_>, page_offset: u64, config: KeyConfig) -> u64 {
    let flags = u64::from(config.decoder_version) << 1 | u64::from(config.smp);
    let mut key = absorb(absorb(KEY_START, flags), page_offset);
    key = absorb(key, words.count() as u64);
    let mut index = 0;
    while index < words.count() {
        key = absorb(key, u64::from(words.word(index)));
        index += 1;
    }
    key
}

#[must_use]
pub fn validate<H: Host>(host: &H, cpu: &Cpu, block: &Block) -> bool {
    let page = block.host & !PAGE_OFFSET_MASK;
    let at = first_op(cpu, block);
    let count = usize::from(block.ninsn);
    let ops = &cpu.ops.slots[at..at + count];
    let Some(raw) = raw_words(cpu, block) else {
        return false;
    };
    let mut pc = block.pc;
    let mut index = 0;
    while index < count {
        if host.read::<u32>(page + (pc & PAGE_OFFSET_MASK)) != raw.word(index) {
            return false;
        }
        pc = next_pc(ops[index].lo, ops[index].hi, pc);
        index += 1;
    }
    true
}

#[derive(Clone, Copy, Debug)]
pub struct A64Blocks;

impl<H: Host> BlockHooks<H> for A64Blocks {
    const MAX_SLOTS: usize = MAX_SLOTS;

    fn check(pc: u64) -> bool {
        check(pc)
    }

    fn validate(host: &H, cpu: &Cpu, block: &Block) -> bool {
        validate(host, cpu, block)
    }

    fn decode(host: &H, cpu: &mut Cpu, pc: u64, host_address: u64) -> Block {
        decode_block(host, cpu, pc, host_address)
    }
}

#[must_use]
pub fn pc_at(cpu: &Cpu, block: &Block, retired: usize) -> u64 {
    let at = first_op(cpu, block);
    let ops = &cpu.ops.slots[at..at + retired];
    let mut pc = block.pc;
    let mut index = 0;
    while index < retired {
        pc = next_pc(ops[index].lo, ops[index].hi, pc);
        index += 1;
    }
    pc
}

#[must_use]
pub fn decode_block<H: Host>(host: &H, cpu: &mut Cpu, pc: u64, host_address: u64) -> Block {
    let start = usize::try_from(cpu.front.ops_used).unwrap_or(usize::MAX);
    let page = host_address & !PAGE_OFFSET_MASK;
    let window = &mut cpu.ops.slots[start..=start + MAX_BLOCK];
    let mut raw = [0_u32; MAX_BLOCK];
    let mut count = 0;
    let mut cur = pc;
    let mut ended = false;
    let mut last_generic = false;
    let mut mask = 0_u64;
    while count < MAX_BLOCK {
        let word = host.read::<u32>(page + (cur & PAGE_OFFSET_MASK));
        let shaped = shape(word, cur, pc, count + 1 < MAX_BLOCK);
        raw[count] = word;
        mask |= 1 << ((cur & PAGE_OFFSET_MASK) >> CHUNK_SHIFT);
        window[count] = slot_of(&shaped.op);
        last_generic = matches!(shaped.op.kind, Kind::Generic);
        cur = shaped.cur;
        ended = shaped.ended;
        count += 1;
        if ended || !continues_past(cur, pc) {
            break;
        }
    }
    let insns = count;
    if !ended || last_generic {
        window[count] = slot_of(&goto_op(cur));
        count += 1;
    }
    store_raw_words(&mut cpu.ops.slots[start + count..], &raw[..insns]);
    cpu.front.ops_used += (count + insns.div_ceil(WORDS_PER_SLOT)) as u64;
    Block {
        pc,
        host: host_address,
        end_pc: cur,
        op: u32::try_from(start).unwrap_or(u32::MAX),
        n: u16::try_from(count).unwrap_or(u16::MAX),
        ninsn: u16::try_from(insns).unwrap_or(u16::MAX),
        mask,
        ..Block::default()
    }
}
