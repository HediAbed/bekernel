#![expect(clippy::cast_possible_truncation, reason = "the test indices are small")]

use kwemu_mmu::testing::Fixture;
use kwemu_mmu::{Scan, Tlb, XTlb, chunk_mask};
use kwemu_state::layout::values;

const PAGE: u64 = 4096;
const SLOT_COUNT: u64 = values::MARKS as u64;
const HOST_A: u64 = 0x2000_0000;
const HOST_B: u64 = HOST_A + SLOT_COUNT * PAGE;
const HOST_C: u64 = HOST_A + PAGE;
const VPN_A: u64 = 0x100;
const VPN_B: u64 = 0x101;
const VPN_C: u64 = 0x102;
const ALIAS_VPN: u64 = 0x903;
const FIRST_CHUNK: u64 = 1;
const SECOND_CHUNK: u64 = 1 << 1;
const CHUNKS: u64 = FIRST_CHUNK | SECOND_CHUNK;
const FRESH: u64 = 1000;
const GENERATION_A: u64 = 11;
const GENERATION_ALIAS: u64 = 12;
const GENERATION_B: u64 = 13;

fn write_entry(fixture: &mut Fixture, vpn: u64, host: u64) {
    let index = (vpn % values::DTLB_ENTRIES as u64) as usize;
    fixture.cpu.front.tlb_w[index] = Tlb { tag: vpn, add: host.wrapping_sub(vpn << 12) };
}

fn flagged(fixture: &Fixture, vpn: u64) -> bool {
    let index = (vpn % values::DTLB_ENTRIES as u64) as usize;
    fixture.cpu.front.tlb_w[index].tag & values::CODE_FLAG != 0
}

fn exec_entry(fixture: &mut Fixture, way: usize, vpn: u64, host: u64, generation: u64) {
    let set = (vpn % values::EXEC_TLB_SETS as u64) as usize * 2;
    fixture.cpu.front.tlb_x[set + way] =
        XTlb { tag: vpn, add: host.wrapping_sub(vpn << 12), generation, flags: 0 };
}

fn generation(fixture: &Fixture, vpn: u64) -> u64 {
    fixture.cpu.front.exec_generation(vpn << 12)
}

fn mark_slot(fixture: &Fixture, host: u64) -> (u64, u64) {
    let mark = fixture.cpu.front.marks[((host >> 12) % SLOT_COUNT) as usize];
    (mark.key, mark.mask)
}

#[test]
fn a_chunk_mask_covers_exactly_the_sixty_four_byte_chunks_a_store_touches() {
    assert_eq!(chunk_mask(0, 1), 1);
    assert_eq!(chunk_mask(63, 1), 1);
    assert_eq!(chunk_mask(63, 2), 0b11);
    assert_eq!(chunk_mask(128, 64), 1 << 2);
    assert_eq!(chunk_mask(120, 16), 0b110);
    assert_eq!(chunk_mask(0, 8), 1);
}

#[test]
fn a_chunk_mask_reaching_the_last_chunk_does_not_overflow() {
    assert_eq!(chunk_mask(0, PAGE), u64::MAX);
    assert_eq!(chunk_mask(PAGE - 64, 64), 1 << 63);
    assert_eq!(chunk_mask(PAGE - 1, 1), 1 << 63);
    assert_eq!(chunk_mask(PAGE - 65, 65), 0b11 << 62);
    assert_eq!(chunk_mask(PAGE - 129, 129), 0b111 << 61);
}

#[test]
fn a_page_is_marked_only_with_chunk_bits_and_a_key_that_is_its_own_or_wild() {
    let mut fixture = Fixture::new();
    assert!(!fixture.cpu.front.is_marked(HOST_A));
    assert_eq!(fixture.cpu.front.mark_chunks(HOST_A, CHUNKS), Scan::Page);
    assert!(fixture.cpu.front.is_marked(HOST_A + 0x123));
    assert!(!fixture.cpu.front.is_marked(HOST_C));
    assert!(
        !fixture.cpu.front.is_marked(HOST_B),
        "a page sharing the slot is not marked unless the slot is wild"
    );
    assert_eq!(fixture.cpu.front.mark_chunks(HOST_B, FIRST_CHUNK), Scan::Slot);
    assert!(fixture.cpu.front.is_marked(HOST_A));
    assert!(fixture.cpu.front.is_marked(HOST_B));
}

#[test]
fn marking_more_chunks_of_a_marked_page_scans_nothing() {
    let mut fixture = Fixture::new();
    assert_eq!(fixture.cpu.front.mark_chunks(HOST_A, FIRST_CHUNK), Scan::Page);
    assert_eq!(fixture.cpu.front.mark_chunks(HOST_A, SECOND_CHUNK), Scan::None);
    assert_eq!(mark_slot(&fixture, HOST_A), (HOST_A | 1, CHUNKS));
}

#[test]
fn a_slot_whose_bits_are_gone_is_taken_over_by_the_next_page_without_going_wild() {
    let mut fixture = Fixture::new();
    fixture.cpu.front.mark_chunks(HOST_A, FIRST_CHUNK);
    assert!(!fixture.cpu.front.code_store(HOST_A, 1).marked);
    assert_eq!(fixture.cpu.front.mark_chunks(HOST_B, SECOND_CHUNK), Scan::Page);
    assert_eq!(mark_slot(&fixture, HOST_B), (HOST_B | 1, SECOND_CHUNK));
}

#[test]
fn a_wild_slot_gets_flagged_again_when_it_gets_bits_after_being_emptied() {
    let mut fixture = Fixture::new();
    fixture.cpu.front.mark_chunks(HOST_A, FIRST_CHUNK);
    fixture.cpu.front.mark_chunks(HOST_B, FIRST_CHUNK);
    fixture.cpu.front.marks[((HOST_A >> 12) % SLOT_COUNT) as usize].mask = 0;
    assert_eq!(fixture.cpu.front.mark_chunks(HOST_A, SECOND_CHUNK), Scan::Slot);
    assert_eq!(fixture.cpu.front.mark_chunks(HOST_B, FIRST_CHUNK), Scan::None);
}

#[test]
fn the_first_mark_of_a_page_flags_its_write_entries_and_nobody_elses() {
    let mut fixture = Fixture::new();
    write_entry(&mut fixture, VPN_A, HOST_A);
    write_entry(&mut fixture, VPN_C, HOST_C);
    fixture.cpu.front.mark_code(HOST_A, CHUNKS);
    assert!(flagged(&fixture, VPN_A));
    assert!(!flagged(&fixture, VPN_C));
}

#[test]
fn marking_more_chunks_later_does_not_rescan_the_write_entries() {
    let mut fixture = Fixture::new();
    fixture.cpu.front.mark_code(HOST_A, FIRST_CHUNK);
    write_entry(&mut fixture, VPN_A, HOST_A);
    fixture.cpu.front.mark_code(HOST_A, SECOND_CHUNK);
    assert!(!flagged(&fixture, VPN_A));
}

#[test]
fn a_page_that_turns_its_slot_wild_flags_the_entries_of_every_page_hashing_to_that_slot() {
    let mut fixture = Fixture::new();
    write_entry(&mut fixture, VPN_A, HOST_A);
    write_entry(&mut fixture, VPN_B, HOST_B);
    write_entry(&mut fixture, VPN_C, HOST_C);
    fixture.cpu.front.mark_code(HOST_A, FIRST_CHUNK);
    assert!(flagged(&fixture, VPN_A));
    assert!(!flagged(&fixture, VPN_B));
    fixture.cpu.front.mark_code(HOST_B, FIRST_CHUNK);
    assert!(flagged(&fixture, VPN_B));
    assert!(!flagged(&fixture, VPN_C));
}

#[test]
fn entries_already_flagged_or_invalid_are_left_alone() {
    let mut fixture = Fixture::new();
    write_entry(&mut fixture, VPN_A, HOST_A);
    fixture.cpu.front.tlb_w[(VPN_A % values::DTLB_ENTRIES as u64) as usize].tag |= values::CODE_FLAG;
    let before = fixture.cpu.front.tlb_w;
    fixture.cpu.front.mark_code(HOST_A, CHUNKS);
    assert_eq!(
        fixture.cpu.front.tlb_w[(VPN_A % values::DTLB_ENTRIES as u64) as usize],
        before[(VPN_A % values::DTLB_ENTRIES as u64) as usize]
    );
}

#[test]
fn a_store_into_a_marked_chunk_clears_it_and_gives_every_mapping_of_the_page_a_new_generation() {
    let mut fixture = Fixture::new();
    fixture.cpu.front.generation = FRESH;
    fixture.cpu.front.mark_chunks(HOST_A, CHUNKS);
    exec_entry(&mut fixture, 0, VPN_A, HOST_A, GENERATION_A);
    exec_entry(&mut fixture, 0, ALIAS_VPN, HOST_A, GENERATION_ALIAS);
    exec_entry(&mut fixture, 0, VPN_C, HOST_C, GENERATION_B);
    assert!(fixture.cpu.front.code_store(HOST_A + 8, 8).marked);
    assert_eq!(mark_slot(&fixture, HOST_A).1, SECOND_CHUNK);
    assert!(generation(&fixture, VPN_A) > FRESH);
    assert!(generation(&fixture, ALIAS_VPN) > FRESH);
    assert_ne!(generation(&fixture, VPN_A), generation(&fixture, ALIAS_VPN));
    assert_eq!(generation(&fixture, VPN_C), GENERATION_B);
    assert_eq!(fixture.cpu.front.smc, 1);
}

#[test]
fn a_store_into_an_unmarked_chunk_of_a_marked_page_changes_nothing_but_reports_the_page_still_marked() {
    let mut fixture = Fixture::new();
    fixture.cpu.front.mark_chunks(HOST_A, FIRST_CHUNK);
    exec_entry(&mut fixture, 0, VPN_A, HOST_A, GENERATION_A);
    assert!(fixture.cpu.front.code_store(HOST_A + 128, 4).marked);
    assert_eq!(generation(&fixture, VPN_A), GENERATION_A);
    assert_eq!(fixture.cpu.front.smc, 0);
    assert_eq!(mark_slot(&fixture, HOST_A).1, FIRST_CHUNK);
}

#[test]
fn the_store_that_clears_the_last_marked_chunk_reports_no_code_left() {
    let mut fixture = Fixture::new();
    fixture.cpu.front.mark_chunks(HOST_A, FIRST_CHUNK);
    assert!(!fixture.cpu.front.code_store(HOST_A, 1).marked);
    assert_eq!(fixture.cpu.front.smc, 1);
}

#[test]
fn a_store_to_a_page_that_does_not_own_its_slot_reports_no_code_and_changes_nothing() {
    let mut fixture = Fixture::new();
    fixture.cpu.front.mark_chunks(HOST_A, CHUNKS);
    exec_entry(&mut fixture, 0, VPN_A, HOST_A, GENERATION_A);
    assert!(!fixture.cpu.front.code_store(HOST_B, 8).marked);
    assert_eq!(mark_slot(&fixture, HOST_A), (HOST_A | 1, CHUNKS));
    assert_eq!(generation(&fixture, VPN_A), GENERATION_A);
    assert_eq!(fixture.cpu.front.smc, 0);
}

#[test]
fn a_store_that_spans_two_marked_chunks_clears_both() {
    let mut fixture = Fixture::new();
    fixture.cpu.front.mark_chunks(HOST_A, CHUNKS | 1 << 2);
    assert!(fixture.cpu.front.code_store(HOST_A + 60, 8).marked);
    assert_eq!(mark_slot(&fixture, HOST_A).1, 1 << 2);
}

#[test]
fn a_store_into_a_wild_slot_gives_every_live_exec_entry_a_new_generation() {
    let mut fixture = Fixture::new();
    fixture.cpu.front.generation = FRESH;
    fixture.cpu.front.mark_chunks(HOST_A, FIRST_CHUNK);
    fixture.cpu.front.mark_chunks(HOST_B, FIRST_CHUNK);
    exec_entry(&mut fixture, 0, VPN_A, HOST_A, GENERATION_A);
    exec_entry(&mut fixture, 0, VPN_C, HOST_C, GENERATION_B);
    assert!(!fixture.cpu.front.code_store(HOST_A, 1).marked);
    assert!(generation(&fixture, VPN_A) > FRESH);
    assert!(generation(&fixture, VPN_C) > FRESH);
}

#[test]
fn a_dead_exec_entry_keeps_generation_zero_through_a_code_store() {
    let mut fixture = Fixture::new();
    fixture.cpu.front.mark_chunks(HOST_A, FIRST_CHUNK);
    fixture.cpu.front.code_store(HOST_A, 1);
    let dead = fixture.cpu.front.tlb_x.iter().filter(|entry| entry.generation == 0).count();
    assert_eq!(dead, fixture.cpu.front.tlb_x.len());
}

#[test]
fn clearing_the_marks_forgets_every_page() {
    let mut fixture = Fixture::new();
    fixture.cpu.front.mark_chunks(HOST_A, CHUNKS);
    fixture.cpu.front.mark_chunks(HOST_C, CHUNKS);
    fixture.cpu.front.clear_marks();
    assert!(fixture.cpu.front.marks.iter().all(|mark| mark.key == 0 && mark.mask == 0));
}

#[test]
fn reflagging_after_a_reset_flags_the_entries_of_marked_pages_only() {
    let mut fixture = Fixture::new();
    write_entry(&mut fixture, VPN_A, HOST_A);
    write_entry(&mut fixture, VPN_C, HOST_C);
    fixture.cpu.front.mark_chunks(HOST_A, CHUNKS);
    fixture.cpu.front.flag_marked_writes();
    assert!(flagged(&fixture, VPN_A));
    assert!(!flagged(&fixture, VPN_C));
}
