mod support;

use kwemu_decode::{Kind, Op};
use kwemu_frozen::{Digest, assert_frozen};
use kwemu_interp::block::{KeyConfig, block_key, decode_block};
use kwemu_mmu::raw::raw_words;
use kwemu_mmu::{Block, Cpu};
use support::*;

const PASS_CASES: u64 = 800_000;
const BLOCK_CASES: u64 = 120_000;
const SEED: u64 = 0x9e37_79b9_7f4a_7c15;
const BLOCK_SEED: u64 = 0x2545_f491_4f6c_dd1d;
const MAX_WORDS: u64 = 80;
const PAGE_OFFSET_STEP: u64 = 4;
const PAGE_WORDS: u64 = 1024;
const KEY_CONFIG: KeyConfig = KeyConfig { smp: false, decoder_version: 7 };
const SMP_KEY_CONFIG: KeyConfig = KeyConfig { smp: true, decoder_version: 7 };
const FROZEN_PASS: u64 = 0x3236_ce0d_40af_e5ae;
const FROZEN_BLOCKS: u64 = 0xa17f_58d8_2488_4804;

fn push_op(digest: &mut Digest, op: &Op) {
    digest.push(op_word(op));
    digest.push(op.imm);
}

fn push_pass(digest: &mut Digest, cpu: &mut Cpu, op: &Op, regs: &kwemu_state::Registers, guest: &TestGuest) {
    for kind in [Some(op.kind), side_form(op.kind)].into_iter().flatten() {
        let (next, after, memory) = tier(cpu, &Op { kind, ..*op }, regs, guest);
        digest.push(next as u64);
        for slot in after.slots_ref() {
            digest.push(*slot);
        }
        digest.push_bytes(&memory_bytes(&memory));
    }
}

#[test]
fn every_instruction_kind_still_runs_its_pass_as_it_did() {
    let mut random = Random(SEED);
    let mut cpu = cpu_with_window();
    let mut digest = Digest::new();
    for _ in 0..PASS_CASES {
        let word = group_word(&mut random);
        let decoded = decoded(word);
        digest.push(u64::from(word));
        push_op(&mut digest, &decoded.op);
        if decoded.op.kind == Kind::Generic {
            continue;
        }
        let regs = registers(&mut random);
        let mut guest = TestGuest::new();
        fill_memory(&mut guest, &mut random);
        push_pass(&mut digest, &mut cpu, &decoded.op, &regs, &guest);
    }
    assert_frozen("interpreter pass", digest.finish(), FROZEN_PASS);
}

fn push_block(digest: &mut Digest, cpu: &Cpu, block: &Block) {
    for word in [block.pc, block.host, block.end_pc, u64::from(block.op), block.mask, block.tgen] {
        digest.push(word);
    }
    digest.push(u64::from(block.n));
    digest.push(u64::from(block.ninsn));
    let first = usize::try_from(block.op).unwrap_or_default();
    for slot in &cpu.ops.slots[first..first + usize::from(block.n)] {
        digest.push(slot.lo);
        digest.push(slot.hi);
    }
    if let Some(raw) = raw_words(cpu, block) {
        digest.push(raw.count() as u64);
        for index in 0..raw.count() {
            digest.push(u64::from(raw.word(index)));
        }
        digest.push(block_key(&raw, block.pc & (PAGE - 1), KEY_CONFIG));
        digest.push(block_key(&raw, block.pc & (PAGE - 1), SMP_KEY_CONFIG));
    }
}

#[test]
fn every_generated_block_still_decodes_as_it_did() {
    let mut random = Random(BLOCK_SEED);
    let mut cpu = run_cpu();
    let mut digest = Digest::new();
    for _ in 0..BLOCK_CASES {
        let count = 1 + random.below(MAX_WORDS);
        let words: Vec<u32> = (0..count).map(|_| group_word(&mut random)).collect();
        let offset = random.below(PAGE_WORDS - count) * PAGE_OFFSET_STEP;
        let mut guest = TestGuest::new();
        guest.load_code(BASE + offset, &words);
        cpu.front.ops_used = 0;
        let block = decode_block(&guest, &mut cpu, BASE + offset, BASE + offset);
        push_block(&mut digest, &cpu, &block);
    }
    assert_frozen("block decoding", digest.finish(), FROZEN_BLOCKS);
}
