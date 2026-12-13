use std::boxed::Box;
use std::sync::atomic::Ordering;
use std::vec;
use std::vec::Vec;

use kwemu_mmu::heat::{COMPILED, NEVER, REF_BIT};
use kwemu_mmu::types::{BLOCK_WAYS, POOL_ENTRIES};
use kwemu_mmu::{CompiledCode, Release};
use kwemu_state::layout::values::PAGE_CLOSED;

use super::fake::{
    BRANCH_HERE, BRANCH_ON, Call, DEFAULT_LENGTH, GENERATION, NO_CALLS, NO_SLOTS, NOP, PAGE, SLOT_BASE,
    THRESHOLD, block_at, block_in_way, cpu, free_calls, jit, make_current, member_state,
};
use crate::gather::{find_region, usable};
use crate::host::{COMPILE_WARM, Emitted, Platform};
use crate::policy::already_member;
use crate::pool::{Settings, ask_host};

const SUPERVISOR_CALL: u32 = 0xd400_0001;
const CHAIN_STEP: u64 = 0x100;
const WORD: u64 = 4;
const BRANCH_OFFSET_MASK: u64 = 0x03ff_ffff;
const BRANCH_OPCODE: u32 = 0x1400_0000;
const SAME_SET_STRIDE: u64 = 1 << 28;
const NAMED_ENTRY: usize = 3;
const NAMED_BLOCK: usize = 7;
const RECORDED_OP: u32 = 0x1234;
const OP_ABOVE_SIXTEEN_BITS: u32 = 0x1_0000;

fn branch_to(from: u64, to: u64) -> u32 {
    BRANCH_OPCODE | (u32::try_from((to.wrapping_sub(from) / WORD) & BRANCH_OFFSET_MASK).unwrap())
}

fn chain(cpu: &mut kwemu_mmu::Cpu, length: usize) -> Vec<usize> {
    (0..length)
        .map(|link| {
            let pc = PAGE + CHAIN_STEP * link as u64;
            let words = if link + 1 < length {
                vec![NOP, branch_to(pc + WORD, pc + CHAIN_STEP)]
            } else {
                vec![NOP, BRANCH_ON]
            };
            block_at(cpu, pc, &words)
        })
        .collect()
}

fn compiled_by(cpu: &kwemu_mmu::Cpu, index: usize) -> u32 {
    cpu.block(index).state() & !REF_BIT
}

#[test]
fn a_hot_block_is_emitted_tenured_compiled_and_named_by_its_slot() {
    let mut cpu = cpu();
    let mut jit = jit();
    let block = block_at(&mut cpu, PAGE, &[NOP, NOP, BRANCH_ON]);
    assert!(!jit.acquire(&mut cpu, block));
    assert_eq!(
        jit.calls(),
        [
            Call::Emit { members: vec![u32::try_from(block).unwrap()], limit: 3 },
            Call::Compile { length: DEFAULT_LENGTH, slot: SLOT_BASE, flags: COMPILE_WARM },
        ]
    );
    assert_eq!(cpu.block(block).state(), member_state(0, 0) | REF_BIT);
    assert!(u64::from(cpu.block(block).op) >= cpu.front.nursery);
    let state = &cpu.tail.jit;
    assert_eq!(state.owner[0], u32::try_from(block).unwrap() + 1);
    assert_eq!(state.members[0][0], u16::try_from(block).unwrap() + 1);
    assert_eq!(state.member_op[0][0], cpu.block(block).op);
    assert_eq!((state.size[0], state.max_bytes), (700, 700));
    assert_eq!(state.page[0], PAGE >> 12);
    assert_eq!((state.compiles, state.members_total, state.hand), (1, 1, 1));
    assert_eq!(cpu.head.jit_busy.load(Ordering::SeqCst), 0);
}

#[test]
fn a_block_that_branches_to_itself_is_compiled_alone_and_closes_its_page() {
    let mut cpu = cpu();
    let mut jit = jit();
    let block = block_at(&mut cpu, PAGE, &[BRANCH_HERE]);
    jit.acquire(&mut cpu, block);
    assert_eq!(cpu.tail.jit.page[0], (PAGE >> 12) | PAGE_CLOSED);
}

#[test]
fn a_block_whose_first_op_cannot_be_translated_is_never_compiled_and_counts_a_skip() {
    let mut cpu = cpu();
    let mut jit = jit();
    jit.platform.table_ok = false;
    let block = block_at(&mut cpu, PAGE, &[SUPERVISOR_CALL]);
    assert!(!jit.acquire(&mut cpu, block));
    assert_eq!((cpu.block(block).state(), cpu.tail.jit.skips), (NEVER, 1));
    assert_eq!(jit.calls(), NO_CALLS);
}

#[test]
fn an_unsupported_module_marks_the_hot_block_never_and_a_refusing_host_does_the_same() {
    let mut cpu = cpu();
    let mut jit = jit();
    let first = block_at(&mut cpu, PAGE, &[NOP, BRANCH_ON]);
    jit.platform.emits.push_back(Emitted::Unsupported);
    jit.acquire(&mut cpu, first);
    assert_eq!((cpu.block(first).state(), cpu.tail.jit.skips, cpu.tail.jit.compiles), (NEVER, 1, 0));
    let second = block_at(&mut cpu, PAGE + CHAIN_STEP, &[NOP, BRANCH_ON]);
    jit.platform.refusals.push_back(true);
    jit.acquire(&mut cpu, second);
    assert_eq!((cpu.block(second).state(), cpu.tail.jit.fails, cpu.tail.jit.owner[0]), (NEVER, 1, 0));
    assert_eq!((cpu.tail.jit.size[0], cpu.tail.jit.max_bytes), (700, 700));
}

#[test]
fn an_interrupt_pending_when_the_compile_starts_defers_it_but_still_does_the_asked_flush() {
    let mut cpu = cpu();
    let mut jit = jit();
    let block = block_at(&mut cpu, PAGE, &[NOP, BRANCH_ON]);
    cpu.head.irq_pending = 1;
    jit.platform.irq = 1;
    assert!(!jit.acquire(&mut cpu, block));
    assert_eq!(cpu.block(block).state(), THRESHOLD);
    assert_eq!(jit.calls(), NO_CALLS);
    cpu.head.flush_all.store(1, Ordering::SeqCst);
    assert!(jit.acquire(&mut cpu, block));
    assert_eq!(cpu.front.exec_generation(PAGE), 0);
    assert_eq!((cpu.head.jit_busy.load(Ordering::SeqCst), cpu.head.flush_all.load(Ordering::SeqCst)), (0, 0));
}

#[test]
fn a_flush_asked_while_the_host_compiles_is_done_when_the_window_closes_and_the_caller_is_told() {
    let mut cpu = cpu();
    let mut jit = jit();
    let block = block_at(&mut cpu, PAGE, &[NOP, BRANCH_ON]);
    jit.platform.on_compile = Some(Box::new(|cpu| cpu.head.flush_all.store(1, Ordering::SeqCst)));
    assert!(jit.acquire(&mut cpu, block));
    assert!(cpu.block(block).state() >= COMPILED);
    assert_eq!(cpu.front.exec_generation(PAGE), 0);
    assert_eq!(cpu.head.flush_all.load(Ordering::SeqCst), 0);
}

#[test]
fn a_module_that_does_not_fit_is_emitted_again_with_less_in_it() {
    let mut cpu = cpu();
    let mut jit = jit();
    let blocks = chain(&mut cpu, 5);
    jit.platform.emits.extend([Emitted::Overflow, Emitted::Overflow, Emitted::Module(DEFAULT_LENGTH)]);
    jit.acquire(&mut cpu, blocks[0]);
    let counts: Vec<usize> = jit
        .calls()
        .iter()
        .filter_map(|call| if let Call::Emit { members, .. } = call { Some(members.len()) } else { None })
        .collect();
    assert_eq!(counts, [5, 3, 2]);
    assert_eq!(cpu.tail.jit.shortened, 2);
    assert_eq!(cpu.tail.jit.page[0] & PAGE_CLOSED, PAGE_CLOSED);
}

#[test]
fn a_lone_block_is_cut_to_three_quarters_of_its_ops_until_it_fits_or_gives_up() {
    let mut cpu = cpu();
    let mut jit = jit();
    let block = block_at(&mut cpu, PAGE, &[NOP; 8]);
    jit.platform.emits.extend([Emitted::Overflow, Emitted::Overflow, Emitted::Module(DEFAULT_LENGTH)]);
    jit.acquire(&mut cpu, block);
    let limits: Vec<usize> = jit
        .calls()
        .iter()
        .filter_map(|call| if let Call::Emit { limit, .. } = call { Some(*limit) } else { None })
        .collect();
    assert_eq!(limits, [8, 6, 4]);
    assert_eq!(cpu.tail.jit.shortened, 2);
    let hopeless = block_at(&mut cpu, PAGE + CHAIN_STEP, &[NOP, NOP]);
    jit.platform.emits.extend([Emitted::Overflow; 4]);
    jit.acquire(&mut cpu, hopeless);
    assert_eq!((cpu.block(hopeless).state(), cpu.tail.jit.fails, cpu.tail.jit.shortened), (NEVER, 1, 3));
}

#[test]
fn a_region_follows_branch_targets_and_names_every_member_with_the_hot_block_as_home() {
    let mut cpu = cpu();
    let mut jit = jit();
    let blocks = chain(&mut cpu, 3);
    jit.acquire(&mut cpu, blocks[0]);
    for (member, &block) in blocks.iter().enumerate() {
        assert_eq!(compiled_by(&cpu, block), member_state(0, u32::try_from(member).unwrap()));
        assert_eq!(cpu.tail.jit.members[0][member], u16::try_from(block).unwrap() + 1);
    }
    assert_eq!(cpu.tail.jit.members_total, 3);
}

#[test]
fn a_region_finds_a_branch_target_held_in_any_way_of_its_set_among_blocks_of_other_pcs() {
    for way in 0..BLOCK_WAYS {
        let mut cpu = cpu();
        let mut jit = jit();
        let target = PAGE + CHAIN_STEP;
        let first = block_at(&mut cpu, PAGE, &[NOP, branch_to(PAGE + WORD, target)]);
        for other in (0..BLOCK_WAYS).filter(|&other| other != way) {
            let decoy = target + SAME_SET_STRIDE * (other as u64 + 1);
            block_in_way(&mut cpu, decoy, &[NOP, BRANCH_ON], other);
        }
        let held = block_in_way(&mut cpu, target, &[NOP, BRANCH_ON], way);
        jit.acquire(&mut cpu, first);
        assert_eq!(compiled_by(&cpu, held), member_state(0, 1), "way {way}");
        assert_eq!(cpu.tail.jit.members_total, 2, "way {way}");
    }
}

#[test]
fn the_region_stops_at_the_member_limit_and_closes_when_full() {
    let mut cpu = cpu();
    let mut jit = jit();
    cpu.tail.jit.region_max = 3;
    let blocks = chain(&mut cpu, 6);
    jit.acquire(&mut cpu, blocks[0]);
    assert_eq!(cpu.tail.jit.members_total, 3);
    assert_eq!(cpu.tail.jit.page[0] & PAGE_CLOSED, PAGE_CLOSED);
    assert_eq!(cpu.block(blocks[3]).state(), THRESHOLD);
}

#[test]
fn a_block_of_the_page_that_counted_a_quarter_of_the_threshold_joins_but_a_colder_one_does_not() {
    let mut cpu = cpu();
    let mut jit = jit();
    let hot = block_at(&mut cpu, PAGE, &[NOP, BRANCH_ON]);
    let warm = block_at(&mut cpu, PAGE + CHAIN_STEP, &[NOP, BRANCH_ON]);
    let cold = block_at(&mut cpu, PAGE + 2 * CHAIN_STEP, &[NOP, BRANCH_ON]);
    cpu.block_mut(warm).set_state(THRESHOLD - THRESHOLD / 4);
    cpu.block_mut(cold).set_state(THRESHOLD - THRESHOLD / 4 + 1);
    jit.acquire(&mut cpu, hot);
    assert!(cpu.block(warm).state() >= COMPILED);
    assert_eq!(cpu.block(cold).state(), THRESHOLD - THRESHOLD / 4 + 1);
}

#[test]
fn a_compiled_block_of_another_region_is_not_taken_as_a_member() {
    let mut cpu = cpu();
    let mut jit = jit();
    let blocks = chain(&mut cpu, 2);
    cpu.block_mut(blocks[1]).set_state(COMPILED | 9);
    jit.acquire(&mut cpu, blocks[0]);
    assert_eq!(cpu.tail.jit.members_total, 1);
    assert_eq!(cpu.block(blocks[1]).state(), COMPILED | 9);
}

#[test]
fn an_open_region_of_the_page_is_replaced_by_a_bigger_one_only_on_the_same_host_page() {
    let mut cpu = cpu();
    let mut jit = jit();
    let first = block_at(&mut cpu, PAGE, &[NOP, BRANCH_ON]);
    jit.acquire(&mut cpu, first);
    jit.calls();
    let same_host = block_at(&mut cpu, PAGE + 2 * CHAIN_STEP, &[NOP, BRANCH_ON]);
    jit.acquire(&mut cpu, same_host);
    assert_eq!(free_calls(&jit.calls()), [0]);
    assert_eq!((cpu.tail.jit.grows, cpu.tail.jit.members_total), (1, 3));
    assert_eq!(cpu.tail.jit.owner[0], 0);
    let other = block_at(&mut cpu, PAGE + 3 * CHAIN_STEP, &[NOP, BRANCH_ON]);
    cpu.block_mut(other).host += 1 << 12;
    jit.acquire(&mut cpu, other);
    assert_eq!(free_calls(&jit.calls()), NO_SLOTS);
    assert_eq!(cpu.tail.jit.grows, 1);
}

#[test]
fn an_open_region_is_found_only_while_it_names_fewer_members_than_the_limit() {
    let mut cpu = cpu();
    let mut jit = jit();
    let blocks = chain(&mut cpu, 2);
    jit.acquire(&mut cpu, blocks[0]);
    let probe = block_at(&mut cpu, PAGE + 5 * CHAIN_STEP, &[NOP, BRANCH_ON]);
    let probe = *cpu.block(probe);
    assert_eq!(find_region(&cpu, &probe, 3), Some(0));
    assert_eq!(find_region(&cpu, &probe, 2), None);
    assert_eq!(find_region(&cpu, &probe, 1), None);
}

#[test]
fn a_block_that_branches_to_itself_is_usable_only_once_it_is_compiled() {
    let mut cpu = cpu();
    let jit = jit();
    let generics = jit.platform.generics(0);
    let looping = block_at(&mut cpu, PAGE, &[BRANCH_HERE]);
    let straight = block_at(&mut cpu, PAGE + CHAIN_STEP, &[NOP, BRANCH_ON]);
    assert!(!usable(&cpu, &generics, looping));
    assert!(usable(&cpu, &generics, straight));
    cpu.block_mut(looping).set_state(COMPILED | 1);
    assert!(usable(&cpu, &generics, looping));
}

#[test]
fn dropping_a_member_keeps_the_module_while_another_live_member_holds_it() {
    let mut cpu = cpu();
    let mut jit = jit();
    let blocks = chain(&mut cpu, 3);
    jit.acquire(&mut cpu, blocks[0]);
    jit.calls();
    jit.drop_member(&mut cpu, blocks[1], Release::Other);
    assert_eq!(cpu.block(blocks[1]).state(), NEVER);
    assert_eq!(jit.calls(), NO_CALLS);
    jit.drop_member(&mut cpu, blocks[0], Release::Ring);
    assert_eq!(jit.calls(), NO_CALLS);
    jit.drop_member(&mut cpu, blocks[2], Release::Other);
    assert_eq!(free_calls(&jit.calls()), [0]);
    assert_eq!((cpu.tail.jit.owner[0], cpu.tail.jit.members[0], cpu.tail.jit.frees), (0, [0; 16], 1));
}

#[test]
fn freeing_a_slot_sends_its_holders_back_to_counting_but_leaves_blocks_compiled_elsewhere() {
    let mut cpu = cpu();
    let mut jit = jit();
    let blocks = chain(&mut cpu, 2);
    jit.acquire(&mut cpu, blocks[0]);
    let guest = block_at(&mut cpu, PAGE + 4 * CHAIN_STEP, &[NOP, BRANCH_ON]);
    cpu.block_mut(guest).set_state(COMPILED | 5);
    cpu.tail.jit.members[0][2] = u16::try_from(guest).unwrap() + 1;
    jit.release_all(&mut cpu);
    assert_eq!(cpu.block(blocks[0]).state(), THRESHOLD);
    assert_eq!(cpu.block(blocks[1]).state(), THRESHOLD);
    assert_eq!(cpu.block(guest).state(), COMPILED | 5);
}

#[test]
fn releasing_everything_frees_each_owned_slot_once_in_order() {
    let mut cpu = cpu();
    let mut jit = jit();
    for entry in [3_usize, 9, 700] {
        cpu.tail.jit.owner[entry] = 1;
    }
    jit.release_all(&mut cpu);
    assert_eq!(free_calls(&jit.calls()), [3, 9, 700]);
    assert_eq!(cpu.tail.jit.frees, 3);
    jit.release_all(&mut cpu);
    assert_eq!(jit.calls(), NO_CALLS);
}

fn full_pool(cpu: &mut kwemu_mmu::Cpu) {
    cpu.tail.jit.owner.fill(1);
}

#[test]
fn the_clock_takes_a_free_entry_at_the_hand_and_evicts_an_unreferenced_one() {
    let mut cpu = cpu();
    let mut jit = jit();
    cpu.tail.jit.owner[5] = 0;
    cpu.tail.jit.hand = 5;
    assert_eq!(crate::pool::alloc_slot(&mut jit.platform, &mut cpu), 5);
    assert_eq!((cpu.tail.jit.hand, cpu.tail.jit.evictions), (6, 0));
    full_pool(&mut cpu);
    assert_eq!(crate::pool::alloc_slot(&mut jit.platform, &mut cpu), 6);
    assert_eq!((cpu.tail.jit.hand, cpu.tail.jit.evictions, free_calls(&jit.calls())), (7, 1, vec![6]));
}

#[test]
fn the_clock_gives_a_referenced_entry_a_second_chance_and_clears_the_bit() {
    let mut cpu = cpu();
    let mut jit = jit();
    full_pool(&mut cpu);
    let member = block_at(&mut cpu, PAGE, &[NOP, BRANCH_ON]);
    cpu.block_mut(member).set_state(member_state(10, 0) | REF_BIT);
    cpu.tail.jit.members[10][0] = u16::try_from(member).unwrap() + 1;
    cpu.tail.jit.hand = 10;
    assert_eq!(crate::pool::alloc_slot(&mut jit.platform, &mut cpu), 11);
    assert_eq!(cpu.block(member).state(), member_state(10, 0));
    assert_eq!(cpu.tail.jit.evictions, 1);
    assert_eq!(free_calls(&jit.calls()), [11]);
}

#[test]
fn with_every_entry_referenced_the_clock_clears_a_full_lap_of_bits_and_evicts_where_it_started() {
    let mut cpu = cpu();
    let mut jit = jit();
    full_pool(&mut cpu);
    for entry in 0..POOL_ENTRIES {
        let state = member_state(u32::try_from(entry).unwrap(), 0) | REF_BIT;
        cpu.block_mut(entry).set_state(state);
        cpu.tail.jit.members[entry][0] = u16::try_from(entry).unwrap() + 1;
    }
    cpu.tail.jit.hand = 10;
    assert_eq!(crate::pool::alloc_slot(&mut jit.platform, &mut cpu), 10);
    assert_eq!(free_calls(&jit.calls()), [10]);
    assert_eq!((cpu.tail.jit.hand, cpu.tail.jit.evictions), (11, 1));
    let referenced = (0..POOL_ENTRIES).filter(|&entry| cpu.block(entry).state() & REF_BIT != 0).count();
    assert_eq!(referenced, 0);
}

#[test]
fn a_member_that_left_the_entry_does_not_keep_it_referenced() {
    let mut cpu = cpu();
    let mut jit = jit();
    full_pool(&mut cpu);
    let stale = block_at(&mut cpu, PAGE, &[NOP, BRANCH_ON]);
    cpu.block_mut(stale).set_state(member_state(11, 0) | REF_BIT);
    cpu.tail.jit.members[10][0] = u16::try_from(stale).unwrap() + 1;
    cpu.tail.jit.hand = 10;
    assert_eq!(crate::pool::alloc_slot(&mut jit.platform, &mut cpu), 10);
    assert_eq!(cpu.block(stale).state(), member_state(11, 0) | REF_BIT);
    assert_eq!(cpu.tail.jit.members[10][0], 0);
}

fn compiled_elsewhere(cpu: &mut kwemu_mmu::Cpu, pc: u64) -> usize {
    let block = block_at(cpu, pc, &[NOP, BRANCH_ON]);
    cpu.block_mut(block).set_state(COMPILED | 1);
    block
}

#[test]
fn a_hot_exit_grows_the_region_after_enough_visits_per_kilobyte_and_keeps_the_target_in_its_home() {
    let mut cpu = cpu();
    let mut jit = jit();
    let home = block_at(&mut cpu, PAGE, &[NOP, BRANCH_ON]);
    jit.acquire(&mut cpu, home);
    let target = compiled_elsewhere(&mut cpu, PAGE + 5 * CHAIN_STEP);
    jit.calls();
    for visit in 1..GROW_NEEDED {
        assert!(!jit.note_hot(&mut cpu, 0, target));
        assert_eq!(cpu.block(target).jx.hits, visit);
    }
    assert!(!jit.note_hot(&mut cpu, 0, target));
    assert_eq!(cpu.block(target).jx.hits, 0);
    assert_eq!(cpu.tail.jit.exit_grows, 1);
    let calls = jit.calls();
    assert_eq!(free_calls(&calls), [0]);
    assert!(calls.contains(&Call::Compile {
        length: DEFAULT_LENGTH,
        slot: SLOT_BASE + 1,
        flags: COMPILE_WARM
    }));
    assert_eq!(
        cpu.tail.jit.members[1][..2],
        [u16::try_from(home).unwrap() + 1, u16::try_from(target).unwrap() + 1]
    );
    assert_eq!(cpu.block(target).state(), COMPILED | 1);
}

const GROW_NEEDED: u32 = 4;

#[test]
fn a_bigger_module_needs_proportionally_more_exits_before_it_grows() {
    let mut cpu = cpu();
    let mut jit = jit();
    let home = block_at(&mut cpu, PAGE, &[NOP, BRANCH_ON]);
    jit.acquire(&mut cpu, home);
    cpu.tail.jit.size[0] = 2048;
    let target = compiled_elsewhere(&mut cpu, PAGE + 5 * CHAIN_STEP);
    jit.calls();
    for _ in 0..(2 * GROW_NEEDED - 1) {
        jit.note_hot(&mut cpu, 0, target);
    }
    assert_eq!((cpu.tail.jit.exit_grows, cpu.block(target).jx.hits), (0, 2 * GROW_NEEDED - 1));
    jit.note_hot(&mut cpu, 0, target);
    assert_eq!(cpu.tail.jit.exit_grows, 1);
}

#[test]
fn a_closed_region_does_not_count_exits_and_a_member_with_the_same_decode_is_not_added_again() {
    let mut cpu = cpu();
    let mut jit = jit();
    let blocks = chain(&mut cpu, 2);
    jit.acquire(&mut cpu, blocks[0]);
    let target = compiled_elsewhere(&mut cpu, PAGE + 5 * CHAIN_STEP);
    cpu.tail.jit.page[0] |= PAGE_CLOSED;
    jit.note_hot(&mut cpu, 0, target);
    assert_eq!(cpu.block(target).jx.hits, 0);
    cpu.tail.jit.page[0] &= !PAGE_CLOSED;
    cpu.tail.jit.grow_threshold = 1;
    jit.calls();
    assert!(!jit.note_hot(&mut cpu, 0, blocks[1]));
    assert_eq!(jit.calls(), NO_CALLS);
    assert_eq!((cpu.tail.jit.exit_grows, cpu.block(blocks[1]).jx.hits), (0, 0));
}

#[test]
fn a_full_region_is_closed_instead_of_grown() {
    let mut cpu = cpu();
    let mut jit = jit();
    let blocks = chain(&mut cpu, 2);
    jit.acquire(&mut cpu, blocks[0]);
    cpu.tail.jit.region_max = 2;
    cpu.tail.jit.grow_threshold = 1;
    let target = compiled_elsewhere(&mut cpu, PAGE + 5 * CHAIN_STEP);
    assert!(!jit.note_hot(&mut cpu, 0, target));
    assert_eq!(cpu.tail.jit.page[0] & PAGE_CLOSED, PAGE_CLOSED);
    assert_eq!(cpu.tail.jit.exit_grows, 0);
}

#[test]
fn a_grow_that_does_not_fit_closes_the_old_region_and_keeps_it() {
    let mut cpu = cpu();
    let mut jit = jit();
    let blocks = chain(&mut cpu, 1);
    jit.acquire(&mut cpu, blocks[0]);
    cpu.tail.jit.grow_threshold = 1;
    let target = compiled_elsewhere(&mut cpu, PAGE + 5 * CHAIN_STEP);
    jit.platform.emits.push_back(Emitted::Overflow);
    jit.calls();
    jit.note_hot(&mut cpu, 0, target);
    assert_eq!(free_calls(&jit.calls()), NO_SLOTS);
    assert_eq!((cpu.tail.jit.page[0] & PAGE_CLOSED, cpu.tail.jit.owner[0] != 0), (PAGE_CLOSED, true));
    assert_eq!(cpu.tail.jit.exit_grows, 0);
}

#[test]
fn asking_the_host_sets_the_threshold_from_what_it_offers() {
    let mut cpu = cpu();
    let mut jit = jit();
    jit.platform.caps = 0;
    ask_host(&mut jit.platform, &mut cpu.tail.jit, 1 << 17);
    assert_eq!(cpu.tail.jit.threshold, NEVER);
    jit.platform.caps = crate::module::CAP_AVAILABLE | crate::module::CAP_EAGER;
    ask_host(&mut jit.platform, &mut cpu.tail.jit, 1 << 17);
    assert_eq!(cpu.tail.jit.threshold, 1);
    jit.platform.caps = crate::module::CAP_AVAILABLE;
    ask_host(&mut jit.platform, &mut cpu.tail.jit, 1 << 17);
    assert_eq!((cpu.tail.jit.threshold, cpu.tail.jit.caps), (1 << 17, 1));
    ask_host(&mut jit.platform, &mut cpu.tail.jit, 0);
    assert_eq!(cpu.tail.jit.threshold, 1);
    ask_host(&mut jit.platform, &mut cpu.tail.jit, u32::MAX);
    assert_eq!(cpu.tail.jit.threshold, REF_BIT - 1);
}

#[test]
fn init_sets_the_region_limit_the_grow_threshold_and_the_aes_tables() {
    let mut cpu = cpu();
    let mut jit = jit();
    jit.init(&mut cpu, Settings { threshold: 1 << 17, grow: 32768 });
    assert_eq!((cpu.tail.jit.region_max, cpu.tail.jit.grow_threshold), (16, 32768));
    assert_eq!(cpu.tail.jit.aes.s[0], 0x63);
    jit.init(&mut cpu, Settings { threshold: 1 << 17, grow: 0 });
    assert_eq!(cpu.tail.jit.grow_threshold, u32::MAX);
    assert_eq!(jit.calls(), [Call::Caps, Call::Caps]);
}

#[test]
fn forgetting_the_host_frees_nothing_clears_every_block_and_asks_again() {
    let mut cpu = cpu();
    let mut jit = jit();
    let blocks = chain(&mut cpu, 2);
    jit.acquire(&mut cpu, blocks[0]);
    cpu.block_mut(blocks[0]).jx.hits = 9;
    jit.calls();
    jit.platform.caps = crate::module::CAP_AVAILABLE | crate::module::CAP_EAGER;
    jit.forget_host(&mut cpu, 1 << 17);
    assert_eq!(jit.calls(), [Call::Caps]);
    assert_eq!((cpu.tail.jit.owner[0], cpu.tail.jit.members[0]), (0, [0; 16]));
    assert_eq!((cpu.block(blocks[0]).state(), cpu.block(blocks[0]).jx.hits), (NEVER, 0));
    assert_eq!((cpu.block(blocks[1]).state(), cpu.tail.jit.threshold), (NEVER, 1));
    assert_eq!(cpu.tail.jit.compiles, 1);
}

#[test]
fn the_tenured_numbering_running_out_drops_all_compiled_code_before_compiling() {
    let mut cpu = cpu();
    let mut jit = jit();
    let first = block_at(&mut cpu, PAGE, &[NOP, BRANCH_ON]);
    jit.acquire(&mut cpu, first);
    cpu.front.ten_head = 0xf000_0000;
    let second = block_at(&mut cpu, PAGE + CHAIN_STEP, &[NOP, BRANCH_ON]);
    jit.calls();
    assert!(!jit.acquire(&mut cpu, second));
    let calls = jit.calls();
    assert_eq!(free_calls(&calls), [0]);
    assert!(cpu.block(first).state() < COMPILED);
    assert!(cpu.block(second).state() >= COMPILED);
    make_current(&mut cpu, PAGE);
    assert_eq!(cpu.front.exec_generation(PAGE), GENERATION);
}

#[test]
fn a_member_is_known_again_only_when_its_whole_op_number_matches() {
    let mut cpu = cpu();
    cpu.block_mut(NAMED_BLOCK).op = RECORDED_OP;
    cpu.tail.jit.members[NAMED_ENTRY][0] = u16::try_from(NAMED_BLOCK + 1).unwrap();
    cpu.tail.jit.member_op[NAMED_ENTRY][0] = RECORDED_OP;
    assert!(already_member(&cpu, NAMED_ENTRY, NAMED_BLOCK));
    cpu.block_mut(NAMED_BLOCK).op = RECORDED_OP + OP_ABOVE_SIXTEEN_BITS;
    assert!(!already_member(&cpu, NAMED_ENTRY, NAMED_BLOCK));
}
