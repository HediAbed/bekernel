#![expect(clippy::cast_possible_truncation, reason = "the test values are narrowed on purpose")]

use kwemu_mmu::testing::{FRAME_BYTES, FULL_PERMISSION, Fixture};
use kwemu_mmu::walk::{PAGE_BYTES, pte};
use kwemu_mmu::{Host, PageFault};
use kwemu_state::Access;
use kwemu_state::layout::values;

const FIRST_PAGE: u64 = 0x7000_0000;
const SECOND_PAGE: u64 = FIRST_PAGE + PAGE_BYTES;
const THIRD_PAGE: u64 = SECOND_PAGE + PAGE_BYTES;
const FIRST_FRAME: u64 = 2;
const SECOND_FRAME: u64 = 9;
const THIRD_FRAME: u64 = 4;
const WIDTHS: [u64; 3] = [2, 4, 8];
const PATTERN_MULTIPLIER: u64 = 37;
const DATA_ENTRIES: u64 = values::DTLB_ENTRIES as u64;
const EXEC_SETS: u64 = values::EXEC_TLB_SETS as u64;
const WORD: u64 = 0xd503_201f;
const CHUNK: u64 = 1;
const CHUNK_BYTES: u64 = 64;

fn fill(fixture: &mut Fixture, data_frame: u64) {
    for offset in 0..FRAME_BYTES {
        let byte = (offset * PATTERN_MULTIPLIER + data_frame) as u8;
        fixture.host.write::<u8>(Fixture::data_host(data_frame) + offset, byte);
    }
}

fn byte_at(data_frame: u64, offset: u64) -> u64 {
    u64::from((offset * PATTERN_MULTIPLIER + data_frame) as u8)
}

fn two_pages() -> Fixture {
    let mut fixture = Fixture::new();
    fixture.map(FIRST_PAGE, FIRST_FRAME, FULL_PERMISSION);
    fixture.map(SECOND_PAGE, SECOND_FRAME, FULL_PERMISSION);
    fill(&mut fixture, FIRST_FRAME);
    fill(&mut fixture, SECOND_FRAME);
    fixture
}

fn expected_straddle(back: u64, bytes: u64) -> u64 {
    let mut value = 0;
    for index in 0..bytes {
        let byte = if index < back {
            byte_at(FIRST_FRAME, PAGE_BYTES - back + index)
        } else {
            byte_at(SECOND_FRAME, index - back)
        };
        value |= byte << (8 * index);
    }
    value
}

#[test]
fn a_load_that_stays_in_its_page_reads_the_bytes_there_at_every_width() {
    let mut fixture = two_pages();
    let at = FIRST_PAGE + 0x10;
    for bytes in [1, 2, 4, 8] {
        let mut expected = 0;
        for index in 0..bytes {
            expected |= byte_at(FIRST_FRAME, 0x10 + index) << (8 * index);
        }
        fixture.cpu.flush_all();
        assert_eq!(fixture.mmu().load_bytes(at, bytes), Ok(expected), "{bytes} bytes");
    }
}

#[test]
fn a_load_across_a_page_boundary_joins_the_two_frames_at_every_split() {
    for bytes in WIDTHS {
        for back in 1..bytes {
            let mut fixture = two_pages();
            let value = fixture.mmu().load_bytes(SECOND_PAGE - back, bytes);
            assert_eq!(
                value,
                Ok(expected_straddle(back, bytes)),
                "{bytes} bytes, {back} before the boundary"
            );
            assert_eq!(
                fixture.cpu.front.tlb_r[((FIRST_PAGE >> 12) % DATA_ENTRIES) as usize].tag,
                FIRST_PAGE >> 12
            );
            assert_eq!(
                fixture.cpu.front.tlb_r[((SECOND_PAGE >> 12) % DATA_ENTRIES) as usize].tag,
                SECOND_PAGE >> 12
            );
        }
    }
}

#[test]
fn a_load_whose_second_page_is_unmapped_faults_at_the_start_of_that_page() {
    let mut fixture = two_pages();
    let result = fixture.mmu().load_bytes(THIRD_PAGE - 3, 8);
    assert_eq!(result, Err(PageFault));
    assert_eq!(fixture.cpu.front.fault_addr, THIRD_PAGE);
    assert_eq!(fixture.cpu.front.fault_access, Access::Read as u32);
}

#[test]
fn a_load_whose_first_page_is_unmapped_faults_at_the_address_itself() {
    let mut fixture = two_pages();
    fixture.map(THIRD_PAGE + PAGE_BYTES, THIRD_FRAME, FULL_PERMISSION);
    let result = fixture.mmu().load_bytes(THIRD_PAGE + PAGE_BYTES - 3, 8);
    assert_eq!(result, Err(PageFault));
    assert_eq!(fixture.cpu.front.fault_addr, THIRD_PAGE + PAGE_BYTES - 3);
}

#[test]
fn a_load_that_faults_with_the_first_page_cached_still_reports_the_second_page() {
    let mut fixture = two_pages();
    fixture.map(SECOND_PAGE, SECOND_FRAME, 0);
    fixture.mmu().load_bytes(FIRST_PAGE, 1).unwrap();
    assert_eq!(fixture.mmu().load_bytes(SECOND_PAGE - 4, 8), Err(PageFault));
    assert_eq!(fixture.cpu.front.fault_addr, SECOND_PAGE);
}

#[test]
fn a_store_across_a_page_boundary_splits_the_bytes_between_the_frames() {
    for bytes in WIDTHS {
        for back in 1..bytes {
            let mut fixture = two_pages();
            let value = 0x1122_3344_5566_7788_u64 >> (8 * (8 - bytes));
            assert_eq!(fixture.mmu().store_bytes(SECOND_PAGE - back, bytes, value), Ok(false));
            let mut read_back = 0;
            for index in 0..bytes {
                let frame = if index < back { FIRST_FRAME } else { SECOND_FRAME };
                let offset = if index < back { PAGE_BYTES - back + index } else { index - back };
                let byte = u64::from(fixture.host.read::<u8>(Fixture::data_host(frame) + offset));
                read_back |= byte << (8 * index);
            }
            assert_eq!(read_back, value, "{bytes} bytes, {back} before the boundary");
        }
    }
}

#[test]
fn a_store_whose_second_page_is_read_only_writes_nothing_to_the_first() {
    let mut fixture = two_pages();
    fixture.map(SECOND_PAGE, SECOND_FRAME, FULL_PERMISSION & !pte::WRITABLE & !pte::DIRTY);
    let before = fixture.host.memory.clone();
    assert_eq!(fixture.mmu().store_bytes(SECOND_PAGE - 4, 8, u64::MAX), Err(PageFault));
    assert_eq!(fixture.host.memory, before);
    assert_eq!(fixture.cpu.front.fault_addr, SECOND_PAGE);
    assert_eq!(fixture.cpu.front.fault_access, Access::Write as u32);
}

#[test]
fn a_store_to_a_page_holding_code_reports_it_and_a_plain_store_does_not() {
    let mut fixture = two_pages();
    fixture.mmu().store_bytes(FIRST_PAGE, 4, 1).unwrap();
    fixture.cpu.front.mark_code(Fixture::data_host(FIRST_FRAME), CHUNK);
    assert_eq!(fixture.mmu().store_bytes(SECOND_PAGE, 4, 1), Ok(false));
    fixture.cpu.front.tlb_w.fill(kwemu_mmu::Tlb { tag: values::INVALID_TAG, add: 0 });
    assert_eq!(fixture.mmu().store_bytes(FIRST_PAGE + 2 * CHUNK_BYTES, 4, 1), Ok(false));
    assert_eq!(fixture.cpu.front.smc, 0);
    assert_eq!(fixture.mmu().store_bytes(FIRST_PAGE, 4, 1), Ok(true));
    assert_eq!(fixture.cpu.front.smc, 1);
}

#[test]
fn a_page_whose_last_code_chunk_was_stored_to_loses_its_write_flag() {
    let mut fixture = two_pages();
    fixture.cpu.front.mark_code(Fixture::data_host(FIRST_FRAME), CHUNK);
    fixture.mmu().store_bytes(FIRST_PAGE, 4, 1).unwrap();
    let index = ((FIRST_PAGE >> 12) % DATA_ENTRIES) as usize;
    assert_eq!(fixture.cpu.front.tlb_w[index].tag, FIRST_PAGE >> 12);
}

#[test]
fn a_slow_store_reports_a_store_into_code_that_an_earlier_store_already_flagged() {
    let mut fixture = two_pages();
    fixture.cpu.front.smc = 1;
    assert_eq!(fixture.mmu().store_bytes(FIRST_PAGE, 4, 1), Ok(true));
    fixture.mmu().store_bytes(FIRST_PAGE, 4, 1).unwrap();
    assert_eq!(fixture.mmu().store_bytes(FIRST_PAGE, 4, 2), Ok(false));
}

#[test]
fn probing_for_a_write_fills_the_write_tlb_without_tracking_a_store_into_code() {
    let mut fixture = two_pages();
    fixture.cpu.front.mark_code(Fixture::data_host(FIRST_FRAME), CHUNK);
    assert_eq!(fixture.mmu().probe(FIRST_PAGE, Access::Write), Ok(()));
    assert_eq!(fixture.cpu.front.smc, 0);
    let index = ((FIRST_PAGE >> 12) % DATA_ENTRIES) as usize;
    assert_eq!(fixture.cpu.front.tlb_w[index].tag, (FIRST_PAGE >> 12) | values::CODE_FLAG);
    let marks_before = fixture.cpu.front.marks;
    assert_eq!(fixture.mmu().probe(FIRST_PAGE, Access::Write), Ok(()));
    assert_eq!(fixture.cpu.front.marks, marks_before);
}

#[test]
fn probing_checks_the_permission_of_the_access_asked_for() {
    let mut fixture = two_pages();
    fixture.map(THIRD_PAGE, THIRD_FRAME, FULL_PERMISSION & !pte::WRITABLE & !pte::EXECUTABLE & !pte::DIRTY);
    assert_eq!(fixture.mmu().probe(THIRD_PAGE, Access::Read), Ok(()));
    assert_eq!(fixture.mmu().probe(THIRD_PAGE, Access::Write), Err(PageFault));
    assert_eq!(fixture.mmu().probe(THIRD_PAGE, Access::Exec), Err(PageFault));
    assert_eq!(fixture.cpu.front.fault_access, Access::Exec as u32);
}

#[test]
fn a_probe_of_a_cached_read_page_walks_nothing() {
    let mut fixture = two_pages();
    fixture.mmu().probe(FIRST_PAGE, Access::Read).unwrap();
    fixture.map(FIRST_PAGE, FIRST_FRAME, 0);
    assert_eq!(fixture.mmu().probe(FIRST_PAGE + 8, Access::Read), Ok(()));
}

#[test]
fn a_store_of_several_lanes_probes_both_pages_before_writing_anything() {
    let mut fixture = two_pages();
    fixture.map(SECOND_PAGE, SECOND_FRAME, FULL_PERMISSION & !pte::WRITABLE & !pte::DIRTY);
    let before = fixture.host.memory.clone();
    let lanes = [1, 2, 3, 4];
    assert_eq!(fixture.mmu().store_lanes(SECOND_PAGE - 16, 8, &lanes), Err(PageFault));
    assert_eq!(fixture.host.memory, before);
}

#[test]
fn a_store_of_several_lanes_writes_each_lane_after_the_other() {
    let mut fixture = two_pages();
    let lanes = [0x11, 0x22, 0x33, 0x44];
    assert_eq!(fixture.mmu().store_lanes(SECOND_PAGE - 16, 8, &lanes), Ok(false));
    for (index, lane) in lanes.iter().enumerate() {
        let at = SECOND_PAGE - 16 + index as u64 * 8;
        assert_eq!(fixture.mmu().load_bytes(at, 8), Ok(*lane));
    }
}

#[test]
fn a_store_of_several_lanes_reports_code_hit_by_any_of_them() {
    let mut fixture = two_pages();
    fixture.cpu.front.mark_code(Fixture::data_host(SECOND_FRAME), CHUNK);
    assert_eq!(fixture.mmu().store_lanes(SECOND_PAGE - 8, 4, &[1, 2]), Ok(false));
    assert_eq!(fixture.mmu().store_lanes(SECOND_PAGE, 4, &[1, 2]), Ok(true));
}

#[test]
fn a_fetch_reads_the_word_from_an_executable_page_and_caches_it() {
    let mut fixture = two_pages();
    fixture.host.write::<u32>(Fixture::data_host(FIRST_FRAME) + 0x40, WORD as u32);
    assert_eq!(fixture.mmu().fetch(FIRST_PAGE + 0x40), Ok(WORD as u32));
    assert_ne!(fixture.cpu.front.exec_generation(FIRST_PAGE), 0);
    fixture.map(THIRD_PAGE, THIRD_FRAME, FULL_PERMISSION & !pte::EXECUTABLE);
    assert_eq!(fixture.mmu().fetch(THIRD_PAGE), Err(PageFault));
    assert_eq!(fixture.cpu.front.fault_access, Access::Exec as u32);
}

#[test]
fn a_fetch_finds_a_page_in_the_second_way_without_walking() {
    let mut fixture = two_pages();
    let colliding = FIRST_PAGE + EXEC_SETS * PAGE_BYTES;
    fixture.map(colliding, THIRD_FRAME, FULL_PERMISSION);
    fixture.mmu().fetch(FIRST_PAGE).unwrap();
    fixture.mmu().fetch(colliding).unwrap();
    let generation = fixture.cpu.front.exec_generation(FIRST_PAGE);
    fixture.map(FIRST_PAGE, FIRST_FRAME, 0);
    assert!(fixture.mmu().fetch(FIRST_PAGE).is_ok());
    assert_eq!(fixture.cpu.front.exec_generation(FIRST_PAGE), generation);
}

#[test]
fn an_instruction_cache_invalidation_renews_the_generations_of_the_page_and_ends_the_block() {
    let mut fixture = two_pages();
    let alias = FIRST_PAGE + 3 * PAGE_BYTES;
    fixture.map(alias, FIRST_FRAME, FULL_PERMISSION);
    fixture.mmu().fetch(FIRST_PAGE).unwrap();
    fixture.mmu().fetch(alias).unwrap();
    let before = (fixture.cpu.front.exec_generation(FIRST_PAGE), fixture.cpu.front.exec_generation(alias));
    fixture.mmu().ic_invalidate(FIRST_PAGE + 4);
    assert_eq!(fixture.cpu.front.smc, 1);
    assert!(fixture.cpu.front.exec_generation(FIRST_PAGE) > before.0);
    assert_eq!(
        fixture.cpu.front.exec_generation(alias),
        before.1,
        "an unmarked page renews only its own mapping"
    );
}

#[test]
fn invalidating_a_marked_page_renews_every_mapping_of_it() {
    let mut fixture = two_pages();
    let alias = FIRST_PAGE + 3 * PAGE_BYTES;
    fixture.map(alias, FIRST_FRAME, FULL_PERMISSION);
    fixture.mmu().fetch(FIRST_PAGE).unwrap();
    fixture.mmu().fetch(alias).unwrap();
    fixture.cpu.front.mark_code(Fixture::data_host(FIRST_FRAME), CHUNK);
    let before = fixture.cpu.front.exec_generation(alias);
    fixture.mmu().ic_invalidate(FIRST_PAGE);
    assert!(fixture.cpu.front.exec_generation(alias) > before);
}

#[test]
fn invalidating_an_unmapped_address_only_ends_the_block() {
    let mut fixture = two_pages();
    fixture.mmu().fetch(FIRST_PAGE).unwrap();
    let before = fixture.cpu.front.exec_generation(FIRST_PAGE);
    fixture.mmu().ic_invalidate(THIRD_PAGE + PAGE_BYTES * 8);
    assert_eq!(fixture.cpu.front.smc, 1);
    assert_eq!(fixture.cpu.front.exec_generation(FIRST_PAGE), before);
}

#[test]
fn writing_to_a_cached_write_page_does_not_consult_the_marks() {
    let mut fixture = two_pages();
    fixture.mmu().store_bytes(FIRST_PAGE, 4, 7).unwrap();
    fixture.cpu.front.mark_chunks(Fixture::data_host(FIRST_FRAME), CHUNK);
    assert_eq!(fixture.mmu().store_bytes(FIRST_PAGE, 4, 8), Ok(false));
    assert_eq!(fixture.cpu.front.smc, 0);
}

#[test]
fn the_host_address_for_atomics_covers_the_whole_access() {
    let mut fixture = two_pages();
    assert_eq!(fixture.mmu().write_host(FIRST_PAGE + 8, 8), Ok(Fixture::data_host(FIRST_FRAME) + 8));
    assert_eq!(fixture.mmu().read_host(SECOND_PAGE + 8), Ok(Fixture::data_host(SECOND_FRAME) + 8));
}
