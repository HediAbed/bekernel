use kwemu_decode::{Decoded, Op, decode, load_into_zero};
use kwemu_frozen::{Digest, Random, assert_frozen};

const SWEEP_WORDS: u32 = 1 << 27;
const SWEEP_SHIFT: u32 = 5;
const SWEEP_LOW_MULTIPLIER: u32 = 0x9d;
const SWEEP_LOW_FOLD: u32 = 5;
const LOW_BITS: u32 = 0x1f;
const SYSTEM_FIRST: u32 = 0xd500_0000;
const SYSTEM_WORDS: u32 = 1 << 22;
const RANDOM_WORDS: u64 = 1 << 22;
const RANDOM_WORD_SHIFT: u32 = 32;
const SEED: u64 = 0x9e37_79b9_7f4a_7c15;
const ORDINARY_PC: u64 = 0x40_0000;
const PAGE_END_PC: u64 = 0x40_0ffc;
const WRAPPING_PC: u64 = u64::MAX - 3;
const FROZEN_SINGLE_CPU: u64 = 0x24ab_3f20_421a_bd1c;
const FROZEN_SMP: u64 = 0x30e6_a902_06f8_6665;

fn push_op(digest: &mut Digest, op: &Op) {
    let head = u64::from_le_bytes([op.kind as u8, op.a, op.b, op.c, op.d, op.e, op.f, op.g]);
    digest.push(head);
    digest.push(op.imm);
}

fn push_decoded(digest: &mut Digest, word: u32, pc: u64, smp: bool) {
    let Decoded { op, ends } = decode(word, pc, smp);
    push_op(digest, &op);
    digest.push(u64::from(ends));
    match load_into_zero(word, pc) {
        Some(zero) => {
            digest.push(1);
            push_op(digest, &zero);
        }
        None => digest.push(0),
    }
}

fn swept_word(index: u32) -> u32 {
    let low = index.wrapping_mul(SWEEP_LOW_MULTIPLIER) ^ (index >> SWEEP_LOW_FOLD);
    (index << SWEEP_SHIFT) | (low & LOW_BITS)
}

fn digest_of(smp: bool) -> u64 {
    let mut digest = Digest::new();
    for index in 0..SWEEP_WORDS {
        push_decoded(&mut digest, swept_word(index), ORDINARY_PC, smp);
    }
    for index in 0..SYSTEM_WORDS {
        push_decoded(&mut digest, SYSTEM_FIRST | index, ORDINARY_PC, smp);
    }
    let mut random = Random::new(SEED);
    for _ in 0..RANDOM_WORDS {
        let word = u32::try_from(random.next() >> RANDOM_WORD_SHIFT).unwrap_or_default();
        for pc in [ORDINARY_PC, PAGE_END_PC, WRAPPING_PC] {
            push_decoded(&mut digest, word, pc, smp);
        }
    }
    digest.finish()
}

#[test]
fn the_decoder_still_decodes_every_swept_and_random_word_as_it_did_for_a_single_cpu() {
    assert_frozen("decoder, single cpu", digest_of(false), FROZEN_SINGLE_CPU);
}

#[test]
fn the_decoder_still_decodes_every_swept_and_random_word_as_it_did_for_smp() {
    assert_frozen("decoder, smp", digest_of(true), FROZEN_SMP);
}
