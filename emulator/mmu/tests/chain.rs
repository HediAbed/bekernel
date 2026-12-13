#![allow(clippy::unwrap_used)]

use kwemu_mmu::NoJit;
use kwemu_mmu::arena::{reset_cache, reset_nursery, reset_tenured};
use kwemu_mmu::testing::{FULL_PERMISSION, Fixture};
use kwemu_mmu::transfer::{
    BLOCK_OFFSET_MASK, FOLD_SHIFT, GENERATION_BITS, INDEX_BITS, INDEX_SHIFT, NINSN_MASK, NINSN_SHIFT,
    SLOT_MASK, SLOT_SHIFT, STALE_FROM, empty_pc, pack, set_of,
};
use kwemu_mmu::types::{CLEAR_CAUSES, TRANSFER_PAGES, TRANSFER_SETS};
use kwemu_mmu::{Chain, ClearCause, Cpu};

const PAGE: u64 = 4096;
const FIRST_PAGE: u64 = 0x4000_0000;
const SECOND_PAGE: u64 = FIRST_PAGE + 8 * PAGE;
const THIRD_PAGE: u64 = FIRST_PAGE + 3 * PAGE;
const FIRST_FRAME: u64 = 3;
const SECOND_FRAME: u64 = 4;
const CHUNK: u64 = 1;
const OTHER_CHUNK: u64 = 1 << 20;
const INFO: u64 = 0x0034_5678_9abc_def0;
const OTHER_INFO: u64 = 0x00ed_cba9_8765_4321;
const USABLE_GENERATIONS: u64 = (1 << GENERATION_BITS) - 1;
const FIRST_STAMP: u64 = STALE_FROM;
const OLD_FILTER_ALIAS_PAGES: u64 = 1024;
const SET_STRIDE: u64 = 1 << (FOLD_SHIFT + TRANSFER_SETS.trailing_zeros());
const FILTER_PAGES: u64 = TRANSFER_PAGES as u64;
const WIDE_RANGE_PAGES: u64 = FILTER_PAGES + 1;
const BLOCK_OFFSET: u64 = 0x0012_3450;
const NINSN: u64 = 17;
const SLOT: u32 = 700;
const TABLE_INDEX: u32 = 6_081;
const FIRST_BLOCK: usize = 9;

fn probe(chain: &Chain, pc: u64) -> Option<u64> {
    chain.find(pc)
}

fn stored_pc(chain: &Chain, pc: u64) -> bool {
    chain.sets[set_of(pc)].iter().any(|way| way.pc == pc)
}

fn cached(fixture: &Fixture, pc: u64) -> bool {
    probe(&fixture.cpu.tail.chain, pc).is_some()
}

fn fixture_with(pcs: &[u64]) -> Fixture {
    let mut fixture = Fixture::new();
    fixture.cpu.tail.chain.reset();
    for &pc in pcs {
        fixture.cpu.tail.chain.insert(pc, INFO);
    }
    fixture
}

fn two_mapped_pages() -> Fixture {
    let mut fixture = Fixture::new();
    fixture.cpu.tail.chain.reset();
    fixture.map(FIRST_PAGE, FIRST_FRAME, FULL_PERMISSION);
    fixture.map(SECOND_PAGE, SECOND_FRAME, FULL_PERMISSION);
    fixture
}

fn same_set(first: u64) -> [u64; 3] {
    [first, first + SET_STRIDE, first + 2 * SET_STRIDE]
}

#[test]
fn a_new_cache_answers_no_pc_at_all_not_even_the_ones_its_empty_entries_hold() {
    let fixture = fixture_with(&[]);
    let chain = &fixture.cpu.tail.chain;
    let pcs = (0..TRANSFER_SETS).map(empty_pc).chain([0, u64::MAX, 4, 8, 1 << 47, 0xffff_ffff_ffff_fffc]);
    for pc in pcs {
        assert_eq!(probe(chain, pc), None, "pc {pc:#x}");
    }
}

#[test]
fn an_empty_entry_is_never_current_in_any_generation() {
    let mut fixture = fixture_with(&[]);
    for generation in 1..=USABLE_GENERATIONS {
        fixture.cpu.tail.chain.stamp = generation * STALE_FROM;
        for set in 0..TRANSFER_SETS {
            assert_eq!(
                probe(&fixture.cpu.tail.chain, empty_pc(set)),
                None,
                "set {set} generation {generation}"
            );
        }
    }
}

#[test]
fn an_entry_answers_its_pc_with_the_info_it_was_given_and_no_other_pc() {
    let mut fixture = fixture_with(&[]);
    fixture.cpu.tail.chain.insert(FIRST_PAGE + 8, INFO);
    assert_eq!(probe(&fixture.cpu.tail.chain, FIRST_PAGE + 8), Some(INFO));
    assert_eq!(probe(&fixture.cpu.tail.chain, FIRST_PAGE + 12), None);
    assert_eq!(probe(&fixture.cpu.tail.chain, FIRST_PAGE), None);
}

#[test]
fn two_pcs_of_one_set_both_hit_and_a_third_pushes_out_the_oldest() {
    let [first, second, third] = same_set(FIRST_PAGE + 8);
    assert_eq!(set_of(first), set_of(second));
    assert_eq!(set_of(first), set_of(third));
    let mut fixture = fixture_with(&[first, second]);
    assert!(cached(&fixture, first) && cached(&fixture, second));
    fixture.cpu.tail.chain.insert(third, OTHER_INFO);
    assert!(!cached(&fixture, first));
    assert!(cached(&fixture, second) && cached(&fixture, third));
    assert_eq!(fixture.cpu.tail.chain.sets[set_of(first)][0].pc, third);
}

#[test]
fn inserting_a_pc_again_replaces_its_info_without_taking_a_second_way() {
    let [first, second, _] = same_set(FIRST_PAGE + 8);
    let mut fixture = fixture_with(&[second, first]);
    fixture.cpu.tail.chain.insert(first, OTHER_INFO);
    assert_eq!(probe(&fixture.cpu.tail.chain, first), Some(OTHER_INFO));
    assert!(cached(&fixture, second));
    let ways = fixture.cpu.tail.chain.sets[set_of(first)];
    assert_eq!(ways.iter().filter(|way| way.pc == first).count(), 1);
}

#[test]
fn a_pc_found_in_the_second_way_is_not_kept_twice_when_it_is_inserted_again() {
    let [first, second, _] = same_set(FIRST_PAGE + 8);
    let mut fixture = fixture_with(&[first, second]);
    fixture.cpu.tail.chain.insert(first, OTHER_INFO);
    let ways = fixture.cpu.tail.chain.sets[set_of(first)];
    assert_eq!(ways.iter().filter(|way| way.pc == first).count(), 1);
    assert_eq!(probe(&fixture.cpu.tail.chain, first), Some(OTHER_INFO));
}

#[test]
fn forgetting_a_pc_leaves_its_neighbour_in_the_set_and_the_set_usable() {
    let [first, second, third] = same_set(FIRST_PAGE + 8);
    let mut fixture = fixture_with(&[first, second]);
    fixture.cpu.tail.chain.forget(second);
    assert!(cached(&fixture, first) && !cached(&fixture, second));
    fixture.cpu.tail.chain.forget(first);
    assert!(!cached(&fixture, first));
    assert_eq!(fixture.cpu.tail.chain.sets[set_of(first)][0].pc, empty_pc(set_of(first)));
    fixture.cpu.tail.chain.insert(third, INFO);
    assert!(cached(&fixture, third));
    fixture.cpu.tail.chain.forget(FIRST_PAGE + 4);
    assert!(cached(&fixture, third));
}

#[test]
fn clearing_makes_every_old_entry_invisible_and_empties_the_page_filter() {
    let mut fixture = fixture_with(&[FIRST_PAGE + 8, SECOND_PAGE + 16]);
    assert!(fixture.cpu.tail.chain.holds_page(FIRST_PAGE >> 12));
    fixture.cpu.tail.chain.clear(ClearCause::FlushAll);
    assert!(!cached(&fixture, FIRST_PAGE + 8) && !cached(&fixture, SECOND_PAGE + 16));
    assert!(!fixture.cpu.tail.chain.holds_page(FIRST_PAGE >> 12));
}

#[test]
fn clearing_every_set_of_a_full_cache_is_one_step_and_leaves_no_entry_visible() {
    let mut fixture = fixture_with(&[]);
    let pcs: Vec<u64> = (0..TRANSFER_SETS as u64).map(|index| FIRST_PAGE + 4 * index).collect();
    for &pc in &pcs {
        fixture.cpu.tail.chain.insert(pc, INFO);
    }
    assert!(pcs.iter().all(|&pc| cached(&fixture, pc)));
    let stamp = fixture.cpu.tail.chain.stamp;
    fixture.cpu.tail.chain.clear(ClearCause::FlushAll);
    assert_eq!(fixture.cpu.tail.chain.stamp, stamp + STALE_FROM);
    assert!(pcs.iter().all(|&pc| !cached(&fixture, pc)));
    assert!(pcs.iter().all(|&pc| stored_pc(&fixture.cpu.tail.chain, pc)));
}

#[test]
fn an_entry_written_after_a_clear_is_visible_even_when_a_stale_one_for_the_same_pc_is_still_stored() {
    let mut fixture = fixture_with(&[FIRST_PAGE + 8]);
    fixture.cpu.tail.chain.clear(ClearCause::FlushAll);
    assert!(!cached(&fixture, FIRST_PAGE + 8));
    fixture.cpu.tail.chain.insert(FIRST_PAGE + 8, INFO);
    assert_eq!(probe(&fixture.cpu.tail.chain, FIRST_PAGE + 8), Some(INFO));
}

#[test]
fn a_stale_entry_in_one_way_does_not_hide_a_current_entry_in_the_other() {
    let [first, second, _] = same_set(FIRST_PAGE + 8);
    let mut fixture = fixture_with(&[first]);
    fixture.cpu.tail.chain.clear(ClearCause::FlushAll);
    fixture.cpu.tail.chain.insert(second, OTHER_INFO);
    assert!(!cached(&fixture, first));
    assert_eq!(probe(&fixture.cpu.tail.chain, second), Some(OTHER_INFO));
}

#[test]
fn clearing_a_cache_nothing_was_added_to_keeps_its_generation() {
    let mut fixture = fixture_with(&[FIRST_PAGE + 8]);
    fixture.cpu.tail.chain.clear(ClearCause::FlushAll);
    let stamp = fixture.cpu.tail.chain.stamp;
    fixture.cpu.tail.chain.clear(ClearCause::FlushAll);
    fixture.cpu.flush_all();
    assert_eq!(fixture.cpu.tail.chain.stamp, stamp);
}

#[test]
fn bits_an_insert_passes_in_the_generation_field_do_not_change_the_generation_it_is_stored_in() {
    let mut fixture = fixture_with(&[]);
    fixture.cpu.tail.chain.clear(ClearCause::FlushAll);
    fixture.cpu.tail.chain.insert(FIRST_PAGE + 8, INFO);
    fixture.cpu.tail.chain.clear(ClearCause::FlushAll);
    fixture.cpu.tail.chain.insert(FIRST_PAGE + 8, u64::MAX);
    assert_eq!(probe(&fixture.cpu.tail.chain, FIRST_PAGE + 8), Some(STALE_FROM - 1));
    fixture.cpu.tail.chain.clear(ClearCause::FlushAll);
    assert!(!cached(&fixture, FIRST_PAGE + 8));
}

#[test]
fn after_every_generation_has_been_used_a_clear_rewrites_all_sets_and_no_old_entry_matches_again() {
    let mut fixture = fixture_with(&[FIRST_PAGE + 8]);
    let oldest = FIRST_PAGE + 8;
    for clears in 1..USABLE_GENERATIONS {
        fixture.cpu.tail.chain.clear(ClearCause::FlushAll);
        fixture.cpu.tail.chain.insert(SECOND_PAGE + 4 * clears, INFO);
        assert!(!cached(&fixture, oldest), "after {clears} clears");
        assert!(stored_pc(&fixture.cpu.tail.chain, oldest), "after {clears} clears");
    }
    fixture.cpu.tail.chain.clear(ClearCause::FlushAll);
    assert_eq!(fixture.cpu.tail.chain.stamp, FIRST_STAMP);
    assert!(!stored_pc(&fixture.cpu.tail.chain, oldest));
    assert!(!cached(&fixture, oldest));
    for (set, ways) in fixture.cpu.tail.chain.sets.iter().enumerate() {
        assert!(ways.iter().all(|way| way.pc == empty_pc(set) && way.info == 0));
    }
    fixture.cpu.tail.chain.insert(oldest, OTHER_INFO);
    assert_eq!(probe(&fixture.cpu.tail.chain, oldest), Some(OTHER_INFO));
}

#[test]
fn an_address_space_switch_makes_the_transfers_of_the_previous_space_invisible() {
    let mut fixture = fixture_with(&[FIRST_PAGE + 8, SECOND_PAGE + 8]);
    fixture.cpu.head.pgd = 0x1000;
    fixture.cpu.flush_all();
    assert!(!cached(&fixture, FIRST_PAGE + 8) && !cached(&fixture, SECOND_PAGE + 8));
    fixture.cpu.tail.chain.insert(FIRST_PAGE + 8, OTHER_INFO);
    assert_eq!(probe(&fixture.cpu.tail.chain, FIRST_PAGE + 8), Some(OTHER_INFO));
}

#[test]
fn a_page_that_aliased_in_the_old_thousand_page_filter_does_not_clear_the_cache() {
    let first = FIRST_PAGE >> 12;
    let mut fixture = fixture_with(&[FIRST_PAGE + 8]);
    assert!(!fixture.cpu.tail.chain.holds_page(first + OLD_FILTER_ALIAS_PAGES));
    let alias = FIRST_PAGE + OLD_FILTER_ALIAS_PAGES * PAGE;
    fixture.cpu.flush_range(alias, alias + PAGE);
    assert!(cached(&fixture, FIRST_PAGE + 8));
}

#[test]
fn a_page_is_held_only_in_the_generation_it_was_inserted_in() {
    let mut fixture = fixture_with(&[FIRST_PAGE + 8]);
    assert!(fixture.cpu.tail.chain.holds_page(FIRST_PAGE >> 12));
    fixture.cpu.tail.chain.clear(ClearCause::FlushAll);
    assert!(!fixture.cpu.tail.chain.holds_page(FIRST_PAGE >> 12));
    fixture.cpu.tail.chain.insert(SECOND_PAGE + 8, INFO);
    assert!(fixture.cpu.tail.chain.holds_page(SECOND_PAGE >> 12));
    assert!(!fixture.cpu.tail.chain.holds_page(FIRST_PAGE >> 12));
}

#[test]
fn clearing_a_page_that_the_filter_does_not_hold_changes_nothing() {
    let mut fixture = fixture_with(&[FIRST_PAGE + 8]);
    fixture.cpu.tail.chain.clear_page(SECOND_PAGE >> 12, ClearCause::FlushAll);
    assert!(cached(&fixture, FIRST_PAGE + 8));
    fixture.cpu.tail.chain.clear_page(FIRST_PAGE >> 12, ClearCause::FlushAll);
    assert!(!cached(&fixture, FIRST_PAGE + 8));
}

#[test]
fn a_flush_of_everything_forgets_every_entry() {
    let mut fixture = fixture_with(&[FIRST_PAGE + 8, SECOND_PAGE + 8]);
    fixture.cpu.flush_all();
    assert!(!cached(&fixture, FIRST_PAGE + 8) && !cached(&fixture, SECOND_PAGE + 8));
}

#[test]
fn a_range_flush_forgets_the_entries_when_it_covers_a_cached_page_and_keeps_them_otherwise() {
    let mut fixture = fixture_with(&[FIRST_PAGE + 8]);
    fixture.cpu.flush_range(SECOND_PAGE, SECOND_PAGE + PAGE);
    assert!(cached(&fixture, FIRST_PAGE + 8));
    fixture.cpu.flush_range(FIRST_PAGE + 100, FIRST_PAGE + 104);
    assert!(!cached(&fixture, FIRST_PAGE + 8));
}

#[test]
fn a_range_flush_of_a_page_that_is_not_in_the_exec_tlb_still_forgets_the_entries() {
    let mut fixture = fixture_with(&[FIRST_PAGE + 8]);
    assert_eq!(fixture.cpu.front.exec_generation(FIRST_PAGE), 0);
    fixture.cpu.flush_range(FIRST_PAGE, FIRST_PAGE + PAGE);
    assert!(!cached(&fixture, FIRST_PAGE + 8));
}

#[test]
fn a_range_flush_wider_than_the_page_filter_forgets_every_entry() {
    let mut fixture = fixture_with(&[FIRST_PAGE + 8]);
    let far = FIRST_PAGE + (FILTER_PAGES + 7) * PAGE;
    fixture.cpu.flush_range(far, far + WIDE_RANGE_PAGES * PAGE);
    assert!(!cached(&fixture, FIRST_PAGE + 8));
}

#[test]
fn a_range_flush_of_more_pages_than_the_exec_tlb_has_sets_keeps_entries_it_does_not_cover() {
    let mut fixture = fixture_with(&[FIRST_PAGE + 8]);
    let wide = (kwemu_state::layout::values::EXEC_TLB_SETS as u64 + 4) * PAGE;
    fixture.cpu.flush_range(SECOND_PAGE, SECOND_PAGE + wide);
    assert!(cached(&fixture, FIRST_PAGE + 8));
}

#[test]
fn an_empty_or_backwards_range_flush_forgets_nothing() {
    let mut fixture = fixture_with(&[FIRST_PAGE + 8]);
    fixture.cpu.flush_range(FIRST_PAGE, FIRST_PAGE);
    fixture.cpu.flush_range(FIRST_PAGE + PAGE, FIRST_PAGE);
    assert!(cached(&fixture, FIRST_PAGE + 8));
}

#[test]
fn retiring_every_exec_generation_forgets_every_entry_even_with_an_empty_exec_tlb() {
    let mut fixture = fixture_with(&[FIRST_PAGE + 8]);
    fixture.cpu.retire_all();
    assert!(!cached(&fixture, FIRST_PAGE + 8));
}

#[test]
fn an_instruction_cache_invalidation_of_a_cached_page_forgets_the_entries() {
    let mut fixture = fixture_with(&[FIRST_PAGE + 8]);
    fixture.mmu().ic_invalidate(FIRST_PAGE + 100);
    assert!(!cached(&fixture, FIRST_PAGE + 8));
}

#[test]
fn an_instruction_cache_invalidation_of_a_page_without_entries_keeps_the_others() {
    let mut fixture = fixture_with(&[FIRST_PAGE + 8]);
    fixture.mmu().ic_invalidate(THIRD_PAGE);
    assert!(cached(&fixture, FIRST_PAGE + 8));
}

#[test]
fn invalidating_a_marked_page_forgets_the_entries_of_every_mapping_of_it() {
    let mut fixture = two_mapped_pages();
    let alias = FIRST_PAGE + 5 * PAGE;
    fixture.map(alias, FIRST_FRAME, FULL_PERMISSION);
    fixture.cpu.front.mark_code(Fixture::data_host(FIRST_FRAME), CHUNK);
    fixture.cpu.tail.chain.insert(alias + 8, INFO);
    fixture.mmu().ic_invalidate(FIRST_PAGE);
    assert!(!cached(&fixture, alias + 8));
}

fn marked_writable_page() -> Fixture {
    let mut fixture = two_mapped_pages();
    fixture.mmu().store_bytes(FIRST_PAGE, 4, 7).unwrap();
    fixture.cpu.front.mark_code(Fixture::data_host(FIRST_FRAME), CHUNK);
    fixture
}

#[test]
fn a_store_into_decoded_code_forgets_every_entry_even_when_no_exec_tlb_entry_names_the_page() {
    let mut fixture = marked_writable_page();
    fixture.cpu.tail.chain.insert(SECOND_PAGE + 8, INFO);
    assert_eq!(fixture.cpu.front.exec_generation(FIRST_PAGE), 0);
    assert_eq!(fixture.mmu().store_bytes(FIRST_PAGE, 4, 8), Ok(true));
    assert!(!cached(&fixture, SECOND_PAGE + 8));
}

#[test]
fn a_store_beside_decoded_code_keeps_the_entries() {
    let mut fixture = marked_writable_page();
    fixture.cpu.front.mark_code(Fixture::data_host(FIRST_FRAME), OTHER_CHUNK);
    fixture.cpu.tail.chain.insert(SECOND_PAGE + 8, INFO);
    assert_eq!(fixture.mmu().store_bytes(FIRST_PAGE + 64 * 4, 4, 8), Ok(false));
    assert!(cached(&fixture, SECOND_PAGE + 8));
}

#[test]
fn a_store_to_a_page_with_no_marks_keeps_the_entries() {
    let mut fixture = two_mapped_pages();
    fixture.cpu.tail.chain.insert(FIRST_PAGE + 8, INFO);
    assert_eq!(fixture.mmu().store_bytes(SECOND_PAGE, 4, 8), Ok(false));
    assert!(cached(&fixture, FIRST_PAGE + 8));
}

#[test]
fn every_cache_reset_forgets_every_entry() {
    let mut fixture = fixture_with(&[FIRST_PAGE + 8]);
    reset_cache(&mut NoJit, &mut fixture.cpu);
    assert!(!cached(&fixture, FIRST_PAGE + 8));
    fixture.cpu.tail.chain.insert(FIRST_PAGE + 8, INFO);
    reset_nursery(&mut fixture.cpu);
    assert!(!cached(&fixture, FIRST_PAGE + 8));
    fixture.cpu.tail.chain.insert(FIRST_PAGE + 8, INFO);
    reset_tenured(&mut NoJit, &mut fixture.cpu);
    assert!(!cached(&fixture, FIRST_PAGE + 8));
}

fn remembered(cpu: &mut Cpu, table_index: u32) -> Option<u64> {
    cpu.table.blocks[FIRST_BLOCK].pc = FIRST_PAGE + 32;
    cpu.table.blocks[FIRST_BLOCK].ninsn = u16::try_from(NINSN).unwrap();
    cpu.remember_transfer(FIRST_BLOCK, SLOT, table_index);
    probe(&cpu.tail.chain, FIRST_PAGE + 32)
}

#[test]
fn a_remembered_block_carries_its_offset_size_pool_entry_and_table_index_in_separate_fields() {
    let mut fixture = fixture_with(&[]);
    let info = remembered(&mut fixture.cpu, TABLE_INDEX).unwrap();
    let base = core::ptr::from_ref(&*fixture.cpu).addr() as u64;
    assert_eq!(info & BLOCK_OFFSET_MASK, fixture.cpu.block_address(FIRST_BLOCK) - base);
    assert_eq!((info >> NINSN_SHIFT) & NINSN_MASK, NINSN);
    assert_eq!((info >> SLOT_SHIFT) & SLOT_MASK, u64::from(SLOT));
    assert_eq!(info >> INDEX_SHIFT, u64::from(TABLE_INDEX));
    assert!(info < STALE_FROM);
}

#[test]
fn a_table_index_that_does_not_fit_its_field_is_not_remembered() {
    let mut fixture = fixture_with(&[]);
    assert_eq!(remembered(&mut fixture.cpu, 1 << INDEX_BITS), None);
    assert_eq!(pack(BLOCK_OFFSET, NINSN, SLOT, 1 << INDEX_BITS), None);
    assert!(pack(BLOCK_OFFSET, NINSN, SLOT, (1 << INDEX_BITS) - 1).is_some());
}

#[test]
fn a_pool_entry_a_block_size_or_an_offset_past_their_fields_is_not_packed() {
    assert_eq!(pack(BLOCK_OFFSET, NINSN, 1 << 10, 1), None);
    assert_eq!(pack(BLOCK_OFFSET, 1 << 8, SLOT, 1), None);
    assert_eq!(pack(1 << 24, NINSN, SLOT, 1), None);
}

type Event = fn(&mut Fixture);

fn clears_of(fixture: &Fixture) -> [u64; CLEAR_CAUSES] {
    fixture.cpu.tail.chain.clears
}

fn only(cause: ClearCause) -> [u64; CLEAR_CAUSES] {
    let mut expected = [0; CLEAR_CAUSES];
    expected[cause as usize] = 1;
    expected
}

#[test]
fn a_clear_that_changed_the_generation_is_counted_under_its_cause_and_an_idle_one_is_not() {
    let mut fixture = fixture_with(&[FIRST_PAGE + 8]);
    fixture.cpu.tail.chain.clear(ClearCause::NurseryReset);
    fixture.cpu.tail.chain.clear(ClearCause::TenuredReset);
    assert_eq!(clears_of(&fixture), only(ClearCause::NurseryReset));
}

#[test]
fn every_event_that_clears_the_cache_counts_its_own_cause() {
    let events: [(ClearCause, Event); 8] = [
        (ClearCause::FlushAll, |fixture| fixture.cpu.flush_all()),
        (ClearCause::AddressSpaceSwitch, |fixture| {
            fixture.cpu.flush_all_because(ClearCause::AddressSpaceSwitch);
        }),
        (ClearCause::FlushRange, |fixture| fixture.cpu.flush_range(FIRST_PAGE, FIRST_PAGE + PAGE)),
        (ClearCause::RetireAll, |fixture| fixture.cpu.retire_all()),
        (ClearCause::InvalidateHeldPage, |fixture| fixture.mmu().ic_invalidate(FIRST_PAGE + 100)),
        (ClearCause::CacheReset, |fixture| reset_cache(&mut NoJit, &mut fixture.cpu)),
        (ClearCause::NurseryReset, |fixture| reset_nursery(&mut fixture.cpu)),
        (ClearCause::TenuredReset, |fixture| reset_tenured(&mut NoJit, &mut fixture.cpu)),
    ];
    for (cause, event) in events {
        let mut fixture = fixture_with(&[FIRST_PAGE + 8]);
        event(&mut fixture);
        assert_eq!(clears_of(&fixture), only(cause), "{cause:?}");
    }
}

#[test]
fn a_store_into_decoded_code_counts_as_a_code_store_clear() {
    let mut fixture = marked_writable_page();
    fixture.cpu.tail.chain.insert(SECOND_PAGE + 8, INFO);
    assert_eq!(fixture.mmu().store_bytes(FIRST_PAGE, 4, 8), Ok(true));
    assert_eq!(clears_of(&fixture), only(ClearCause::CodeStore));
}

#[test]
fn an_invalidation_of_a_marked_page_counts_separately_from_one_of_a_held_page() {
    let mut fixture = two_mapped_pages();
    fixture.cpu.front.mark_code(Fixture::data_host(FIRST_FRAME), CHUNK);
    fixture.cpu.tail.chain.insert(SECOND_PAGE + 8, INFO);
    fixture.mmu().ic_invalidate(FIRST_PAGE);
    assert_eq!(clears_of(&fixture), only(ClearCause::InvalidateMarkedPage));
}

#[test]
fn a_retire_of_every_generation_is_counted_even_when_there_was_nothing_to_clear() {
    let mut fixture = fixture_with(&[]);
    fixture.cpu.retire_all();
    fixture.cpu.retire_all();
    assert_eq!(fixture.cpu.tail.counters.retire_all_calls, 2);
    assert_eq!(clears_of(&fixture), [0; CLEAR_CAUSES]);
}
