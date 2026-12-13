use std::vec::Vec;

use kwemu_mmu::heat::COMPILED;
use kwemu_mmu::{CompiledCode, Cpu, Release};

use super::fake::{BRANCH_ON, NOP, PAGE, block_at, cpu, jit};
use crate::pool::{free_slot, window_close};

const STEP: u64 = 0x100;
const WORD: u64 = 4;
const BRANCH_OPCODE: u32 = 0x1400_0000;
const BRANCH_OFFSET_MASK: u64 = 0x03ff_ffff;
const TABLE_INDEX: u32 = 4321;
const GUEST_ENTRY: u32 = 5;

fn branch_to(from: u64, to: u64) -> u32 {
    BRANCH_OPCODE | (u32::try_from((to.wrapping_sub(from) / WORD) & BRANCH_OFFSET_MASK).unwrap())
}

fn region(cpu: &mut Cpu, length: usize) -> Vec<usize> {
    (0..length)
        .map(|link| {
            let pc = PAGE + STEP * link as u64;
            let words = if link + 1 < length {
                std::vec![NOP, branch_to(pc + WORD, pc + STEP)]
            } else {
                std::vec![NOP, BRANCH_ON]
            };
            block_at(cpu, pc, &words)
        })
        .collect()
}

fn cached(cpu: &Cpu, block: usize) -> bool {
    let pc = cpu.block(block).pc;
    cpu.tail.chain.find(pc).is_some()
}

fn remember_all(cpu: &mut Cpu, blocks: &[usize], entry: u32) {
    for &block in blocks {
        cpu.remember_transfer(block, entry, TABLE_INDEX);
        assert!(cached(cpu, block));
    }
}

#[test]
fn dropping_a_member_forgets_its_transfer_and_only_its_transfer() {
    let mut cpu = cpu();
    let mut jit = jit();
    let blocks = region(&mut cpu, 3);
    jit.acquire(&mut cpu, blocks[0]);
    remember_all(&mut cpu, &blocks, 0);
    jit.drop_member(&mut cpu, blocks[1], Release::Other);
    assert!(cached(&cpu, blocks[0]) && !cached(&cpu, blocks[1]) && cached(&cpu, blocks[2]));
}

#[test]
fn dropping_the_last_member_frees_the_slot_and_leaves_no_transfer_behind() {
    let mut cpu = cpu();
    let mut jit = jit();
    let blocks = region(&mut cpu, 2);
    jit.acquire(&mut cpu, blocks[0]);
    remember_all(&mut cpu, &blocks, 0);
    for &block in &blocks {
        jit.drop_member(&mut cpu, block, Release::Ring);
    }
    assert!(blocks.iter().all(|&block| !cached(&cpu, block)));
}

#[test]
fn freeing_a_slot_forgets_the_transfers_of_the_blocks_it_was_home_to_but_not_of_a_guest_copy() {
    let mut cpu = cpu();
    let mut jit = jit();
    let blocks = region(&mut cpu, 2);
    jit.acquire(&mut cpu, blocks[0]);
    let guest = block_at(&mut cpu, PAGE + 4 * STEP, &[NOP, BRANCH_ON]);
    cpu.block_mut(guest).set_state(COMPILED | GUEST_ENTRY);
    cpu.tail.jit.members[0][2] = u16::try_from(guest).unwrap() + 1;
    remember_all(&mut cpu, &blocks, 0);
    remember_all(&mut cpu, &[guest], GUEST_ENTRY);
    free_slot(&mut jit.platform, &mut cpu, 0);
    assert!(!cached(&cpu, blocks[0]) && !cached(&cpu, blocks[1]));
    assert!(cached(&cpu, guest));
}

#[test]
fn releasing_everything_forgets_every_transfer() {
    let mut cpu = cpu();
    let mut jit = jit();
    let blocks = region(&mut cpu, 2);
    jit.acquire(&mut cpu, blocks[0]);
    remember_all(&mut cpu, &blocks, 0);
    jit.release_all(&mut cpu);
    assert!(blocks.iter().all(|&block| !cached(&cpu, block)));
}

#[test]
fn forgetting_the_host_forgets_every_transfer() {
    let mut cpu = cpu();
    let mut jit = jit();
    let blocks = region(&mut cpu, 2);
    jit.acquire(&mut cpu, blocks[0]);
    remember_all(&mut cpu, &blocks, 0);
    jit.forget_host(&mut cpu, 1 << 17);
    assert!(blocks.iter().all(|&block| !cached(&cpu, block)));
}

#[test]
fn a_flush_asked_while_the_host_compiled_forgets_every_transfer_when_the_window_closes() {
    let mut cpu = cpu();
    let mut jit = jit();
    let blocks = region(&mut cpu, 2);
    jit.acquire(&mut cpu, blocks[0]);
    remember_all(&mut cpu, &blocks, 0);
    cpu.head.flush_all.store(1, std::sync::atomic::Ordering::SeqCst);
    assert!(window_close(&mut cpu));
    assert!(blocks.iter().all(|&block| !cached(&cpu, block)));
}

#[test]
fn a_window_that_asked_for_no_flush_keeps_the_transfers() {
    let mut cpu = cpu();
    let mut jit = jit();
    let blocks = region(&mut cpu, 2);
    jit.acquire(&mut cpu, blocks[0]);
    remember_all(&mut cpu, &blocks, 0);
    assert!(!window_close(&mut cpu));
    assert!(blocks.iter().all(|&block| cached(&cpu, block)));
}
