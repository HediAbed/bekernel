#![allow(clippy::unwrap_used)]

mod support;

use std::collections::HashSet;

use kwemu_interp::block::{KeyConfig, MAX_SLOTS, block_key, decode_block};
use kwemu_mmu::raw::raw_words;
use kwemu_mmu::{Block, Cpu};
use support::{BASE, TestGuest, run_cpu};

const ADD_IMMEDIATE: u32 = 0x9100_0000;
const IMMEDIATE_SHIFT: u32 = 10;
const RETURN: u32 = 0xd65f_03c0;
const LONGEST_RUN: usize = 70;
const CONFIG: KeyConfig = KeyConfig { smp: false, decoder_version: 7 };
const PAGE_OFFSET: u64 = 0x240;
const SWEEP_SIZE: u32 = 4000;
const GOLDEN_WORDS: [u32; 5] = [0x9100_0400, 0x9100_0800, 0xd503_201f, 0x8b01_0000, 0xd65f_03c0];
const GOLDEN_KEY: u64 = 0xd112_fdb2_7171_3497;

fn run_of(count: usize) -> Vec<u32> {
    let mut words: Vec<u32> = (0..count)
        .map(|index| ADD_IMMEDIATE | (u32::try_from(index).unwrap() + 1) << IMMEDIATE_SHIFT)
        .collect();
    words.push(RETURN);
    words
}

fn decoded(words: &[u32]) -> (Box<Cpu>, Block) {
    let mut guest = TestGuest::new();
    guest.load_code(BASE, words);
    let mut cpu = run_cpu();
    let block = decode_block(&guest, &mut cpu, BASE, BASE);
    (cpu, block)
}

fn key_of(words: &[u32], offset: u64, config: KeyConfig) -> u64 {
    let (cpu, block) = decoded(words);
    block_key(&raw_words(&cpu, &block).unwrap(), offset, config)
}

#[test]
fn the_raw_words_of_a_block_are_the_instruction_words_in_memory_order() {
    for count in 0..LONGEST_RUN {
        let words = run_of(count);
        let (cpu, block) = decoded(&words);
        let raw = raw_words(&cpu, &block).unwrap();
        let expected = words.len().min(usize::from(block.ninsn));
        assert_eq!(raw.count(), usize::from(block.ninsn));
        for (index, word) in words.iter().enumerate().take(expected) {
            assert_eq!(raw.word(index), *word, "run of {count}, word {index}");
        }
    }
}

#[test]
fn a_block_that_ends_in_a_return_keeps_it_as_its_last_raw_word() {
    for count in [0, 1, 3, 4, 5, 8, 9, 15] {
        let words = run_of(count);
        let (cpu, block) = decoded(&words);
        let raw = raw_words(&cpu, &block).unwrap();
        assert_eq!(raw.count(), count + 1);
        assert_eq!(raw.word(count), RETURN);
    }
}

#[test]
fn raw_words_end_where_the_ops_end() {
    let (cpu, block) = decoded(&run_of(5));
    let raw = raw_words(&cpu, &block).unwrap();
    let after_ops = usize::from(block.n);
    assert_eq!(usize::try_from(cpu.front.ops_used).unwrap(), after_ops + raw.count().div_ceil(4));
    assert!(usize::try_from(cpu.front.ops_used).unwrap() <= MAX_SLOTS);
}

#[test]
fn the_key_is_the_same_for_the_same_words_offset_and_configuration() {
    let words = run_of(6);
    assert_eq!(key_of(&words, PAGE_OFFSET, CONFIG), key_of(&words, PAGE_OFFSET, CONFIG));
}

#[test]
fn changing_any_single_word_changes_the_key() {
    let words = run_of(9);
    let original = key_of(&words, PAGE_OFFSET, CONFIG);
    for index in 0..words.len() - 1 {
        let mut changed = words.clone();
        changed[index] ^= 1 << IMMEDIATE_SHIFT;
        assert_ne!(key_of(&changed, PAGE_OFFSET, CONFIG), original, "word {index}");
    }
}

#[test]
fn a_different_page_offset_changes_the_key() {
    let words = run_of(4);
    assert_ne!(key_of(&words, PAGE_OFFSET, CONFIG), key_of(&words, PAGE_OFFSET + 4, CONFIG));
}

#[test]
fn a_longer_block_with_the_same_leading_words_has_another_key() {
    let short = key_of(&run_of(5), PAGE_OFFSET, CONFIG);
    let long = key_of(&run_of(6), PAGE_OFFSET, CONFIG);
    assert_ne!(short, long);
}

#[test]
fn the_configuration_is_part_of_the_key() {
    let words = run_of(5);
    let base = key_of(&words, PAGE_OFFSET, CONFIG);
    assert_ne!(base, key_of(&words, PAGE_OFFSET, KeyConfig { smp: true, ..CONFIG }));
    assert_ne!(
        base,
        key_of(&words, PAGE_OFFSET, KeyConfig { decoder_version: CONFIG.decoder_version + 1, ..CONFIG })
    );
}

#[test]
fn a_sweep_of_distinct_inputs_has_no_collision() {
    let mut keys = HashSet::new();
    for step in 0..SWEEP_SIZE {
        let mut words = run_of(1 + step as usize % 12);
        words[0] ^= step << IMMEDIATE_SHIFT;
        let offset = u64::from(step % 64) * 4;
        keys.insert(key_of(&words, offset, CONFIG));
    }
    assert_eq!(keys.len(), SWEEP_SIZE as usize);
}

#[test]
fn the_key_of_a_fixed_input_never_changes() {
    assert_eq!(key_of(&GOLDEN_WORDS, PAGE_OFFSET, CONFIG), GOLDEN_KEY);
}
