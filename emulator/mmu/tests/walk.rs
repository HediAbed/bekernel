use kwemu_mmu::testing::{DATA_FRAMES, FULL_PERMISSION, Fixture};
use kwemu_mmu::walk::{PAGE_BYTES, pte};
use kwemu_mmu::{Mmu, PageFault, XTlb};
use kwemu_state::Access;
use kwemu_state::layout::values;

const VA: u64 = 0x7f12_3456_7000;
const VA_OFFSET: u64 = 0x2a8;
const DATA_FRAME: u64 = 5;
const OTHER_FRAME: u64 = 6;
const ALL_BITS: u64 = 0xff;
const FIRST_UNREPRESENTABLE_VA: u64 = 1 << 48;
const EXEC_SETS: u64 = values::EXEC_TLB_SETS as u64;
const DATA_ENTRIES: u64 = values::DTLB_ENTRIES as u64;
const ACCESSES: [Access; 3] = [Access::Read, Access::Write, Access::Exec];
const TOP_LEVEL: u32 = 3;
const SUPERPAGE_LEVELS: [u32; 3] = [1, 2, 3];

fn expected_permission(flags: u64, access: Access) -> bool {
    let valid = flags & pte::VALID != 0;
    let leaf = flags & (pte::READABLE | pte::WRITABLE | pte::EXECUTABLE) != 0;
    let needed = match access {
        Access::Read => pte::READABLE | pte::USER | pte::ACCESSED,
        Access::Write => pte::WRITABLE | pte::USER | pte::ACCESSED | pte::DIRTY,
        Access::Exec => pte::EXECUTABLE | pte::USER | pte::ACCESSED,
    };
    let write_only = flags & pte::WRITABLE != 0 && flags & pte::READABLE == 0;
    valid && leaf && flags & needed == needed && !write_only
}

fn nothing_cached(fixture: &Fixture) -> bool {
    let front = &fixture.cpu.front;
    front.tlb_r.iter().all(|entry| entry.tag == values::INVALID_TAG)
        && front.tlb_w.iter().all(|entry| entry.tag == values::INVALID_TAG)
        && front.tlb_x.iter().all(|entry| entry.tag == values::INVALID_TAG && entry.generation == 0)
}

fn translate(fixture: &mut Fixture, va: u64, access: Access) -> Result<u64, PageFault> {
    fixture.mmu().translate(va, access)
}

#[test]
fn every_combination_of_permission_bits_is_allowed_exactly_when_the_rules_say_so() {
    let mut fixture = Fixture::new();
    for flags in 0..=ALL_BITS {
        fixture.map(VA, DATA_FRAME, flags);
        for access in ACCESSES {
            fixture.cpu.flush_all();
            let result = translate(&mut fixture, VA | VA_OFFSET, access);
            if expected_permission(flags, access) {
                assert_eq!(result, Ok(Fixture::data_host(DATA_FRAME)), "flags {flags:#x} {access:?}");
            } else {
                assert_eq!(result, Err(PageFault), "flags {flags:#x} {access:?}");
                assert!(nothing_cached(&fixture), "a fault must not fill the TLB: {flags:#x} {access:?}");
                assert_eq!(fixture.cpu.front.fault_addr, VA | VA_OFFSET);
                assert_eq!(fixture.cpu.front.fault_access, access as u32);
            }
        }
    }
}

#[test]
fn a_store_needs_the_dirty_bit_but_a_load_and_a_fetch_do_not() {
    let mut fixture = Fixture::new();
    let clean = FULL_PERMISSION & !pte::DIRTY;
    fixture.map(VA, DATA_FRAME, clean);
    assert!(translate(&mut fixture, VA, Access::Read).is_ok());
    assert!(translate(&mut fixture, VA, Access::Exec).is_ok());
    assert_eq!(translate(&mut fixture, VA, Access::Write), Err(PageFault));
}

#[test]
fn write_without_read_is_reserved_even_for_an_instruction_fetch() {
    let mut fixture = Fixture::new();
    let reserved = FULL_PERMISSION & !pte::READABLE;
    fixture.map(VA, DATA_FRAME, reserved);
    for access in ACCESSES {
        assert_eq!(translate(&mut fixture, VA, access), Err(PageFault), "{access:?}");
    }
}

#[test]
fn an_address_with_a_bit_above_the_forty_eighth_faults_without_touching_the_tables() {
    let mut fixture = Fixture::new();
    fixture.map(VA, DATA_FRAME, FULL_PERMISSION);
    for va in [FIRST_UNREPRESENTABLE_VA | VA, FIRST_UNREPRESENTABLE_VA, u64::MAX] {
        assert_eq!(translate(&mut fixture, va, Access::Read), Err(PageFault));
        assert_eq!(fixture.cpu.front.fault_addr, va);
    }
}

#[test]
fn a_leaf_above_level_zero_is_not_a_superpage_but_a_fault() {
    for level in SUPERPAGE_LEVELS {
        let mut fixture = Fixture::new();
        fixture.map_entry(VA, level, Fixture::leaf_entry(DATA_FRAME, FULL_PERMISSION));
        assert_eq!(translate(&mut fixture, VA, Access::Read), Err(PageFault), "level {level}");
    }
}

#[test]
fn a_pointer_entry_at_level_zero_faults() {
    let mut fixture = Fixture::new();
    fixture.map_entry(VA, 0, Fixture::pointer_entry(OTHER_FRAME));
    assert_eq!(translate(&mut fixture, VA, Access::Read), Err(PageFault));
}

#[test]
fn a_missing_table_at_every_level_faults() {
    for level in 0..=TOP_LEVEL {
        let mut fixture = Fixture::new();
        fixture.map(VA, DATA_FRAME, FULL_PERMISSION);
        fixture.map_entry(VA, level, 0);
        assert_eq!(translate(&mut fixture, VA, Access::Read), Err(PageFault), "level {level}");
    }
}

#[test]
fn a_read_fill_records_the_page_and_the_distance_to_its_host_address() {
    let mut fixture = Fixture::new();
    fixture.map(VA, DATA_FRAME, FULL_PERMISSION);
    let host = translate(&mut fixture, VA | VA_OFFSET, Access::Read).unwrap();
    let vpn = VA >> 12;
    let entry = fixture.cpu.front.tlb_r[(vpn % DATA_ENTRIES) as usize];
    assert_eq!(entry.tag, vpn);
    assert_eq!(entry.add, host.wrapping_sub(vpn << 12));
    assert_eq!(host, Fixture::data_host(DATA_FRAME));
}

#[test]
fn a_write_fill_carries_the_code_flag_only_when_the_page_is_marked() {
    let mut fixture = Fixture::new();
    fixture.map(VA, DATA_FRAME, FULL_PERMISSION);
    fixture.map(VA + PAGE_BYTES, OTHER_FRAME, FULL_PERMISSION);
    fixture.cpu.front.mark_code(Fixture::data_host(DATA_FRAME), 1);
    translate(&mut fixture, VA, Access::Write).unwrap();
    translate(&mut fixture, VA + PAGE_BYTES, Access::Write).unwrap();
    let flagged = fixture.cpu.front.tlb_w[((VA >> 12) % DATA_ENTRIES) as usize];
    let plain = fixture.cpu.front.tlb_w[(((VA >> 12) + 1) % DATA_ENTRIES) as usize];
    assert_eq!(flagged.tag, (VA >> 12) | values::CODE_FLAG);
    assert_eq!(plain.tag, (VA + PAGE_BYTES) >> 12);
}

#[test]
fn the_second_exec_fill_of_a_set_pushes_the_first_to_way_one_with_a_fresh_generation() {
    let mut fixture = Fixture::new();
    let colliding = VA + EXEC_SETS * PAGE_BYTES;
    fixture.map(VA, DATA_FRAME, FULL_PERMISSION);
    fixture.map(colliding, OTHER_FRAME, FULL_PERMISSION);
    translate(&mut fixture, VA, Access::Exec).unwrap();
    let first_generation = fixture.cpu.front.exec_generation(VA);
    translate(&mut fixture, colliding, Access::Exec).unwrap();
    let set = ((VA >> 12) % EXEC_SETS) as usize * 2;
    let ways = &fixture.cpu.front.tlb_x[set..set + 2];
    assert_eq!(ways[0].tag, colliding >> 12);
    assert_eq!(ways[1].tag, VA >> 12);
    assert_eq!(ways[1].generation, first_generation);
    assert!(ways[0].generation > ways[1].generation);
}

#[test]
fn the_first_exec_fill_of_an_empty_set_leaves_way_one_untouched() {
    let mut fixture = Fixture::new();
    fixture.map(VA, DATA_FRAME, FULL_PERMISSION);
    let set = ((VA >> 12) % EXEC_SETS) as usize * 2;
    fixture.cpu.front.tlb_x[set + 1] = XTlb { tag: 7, add: 9, generation: 11, flags: 13 };
    translate(&mut fixture, VA, Access::Exec).unwrap();
    assert_eq!(fixture.cpu.front.tlb_x[set + 1], XTlb { tag: 7, add: 9, generation: 11, flags: 13 });
}

#[test]
fn an_exec_fill_keeps_the_reserved_flags_word_zero() {
    let mut fixture = Fixture::new();
    let colliding = VA + EXEC_SETS * PAGE_BYTES;
    fixture.map(VA, DATA_FRAME, FULL_PERMISSION);
    fixture.map(colliding, OTHER_FRAME, FULL_PERMISSION);
    fixture.cpu.front.tlb_x.fill(XTlb { tag: values::INVALID_TAG, add: 0, generation: 0, flags: u64::MAX });
    translate(&mut fixture, VA, Access::Exec).unwrap();
    translate(&mut fixture, colliding, Access::Exec).unwrap();
    let set = ((VA >> 12) % EXEC_SETS) as usize * 2;
    assert_eq!(fixture.cpu.front.tlb_x[set].flags, 0);
    assert_eq!(fixture.cpu.front.tlb_x[set + 1].flags, 0);
}

#[test]
fn every_fill_gets_a_generation_nobody_else_has() {
    let mut fixture = Fixture::new();
    let mut seen = Vec::new();
    for page in 0..DATA_FRAMES.min(EXEC_SETS) {
        let va = VA + page * PAGE_BYTES;
        fixture.map(va, page, FULL_PERMISSION);
        translate(&mut fixture, va, Access::Exec).unwrap();
        seen.push(fixture.cpu.front.exec_generation(va));
    }
    let mut unique = seen.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), seen.len());
    assert!(seen.iter().all(|generation| *generation != 0));
}

#[test]
fn the_host_page_of_a_mapping_ignores_permissions_and_reads_the_tables_when_nothing_is_cached() {
    let mut fixture = Fixture::new();
    fixture.map(VA, DATA_FRAME, pte::VALID | pte::EXECUTABLE);
    let page = Mmu::of(&mut fixture.cpu, &mut fixture.host).host_page_of(VA | VA_OFFSET);
    assert_eq!(page, Some(Fixture::data_host(DATA_FRAME)));
    assert!(nothing_cached(&fixture));
    fixture.map(VA, DATA_FRAME, 0);
    assert_eq!(Mmu::of(&mut fixture.cpu, &mut fixture.host).host_page_of(VA), None);
    assert_eq!(Mmu::of(&mut fixture.cpu, &mut fixture.host).host_page_of(FIRST_UNREPRESENTABLE_VA), None);
}

#[test]
fn flush_all_clears_every_tag_and_generation_but_keeps_the_host_deltas() {
    let mut fixture = Fixture::new();
    fixture.map(VA, DATA_FRAME, FULL_PERMISSION);
    for access in ACCESSES {
        translate(&mut fixture, VA, access).unwrap();
    }
    let kept = fixture.cpu.front.tlb_r[((VA >> 12) % DATA_ENTRIES) as usize].add;
    fixture.cpu.flush_all();
    assert!(nothing_cached(&fixture));
    assert_eq!(fixture.cpu.front.tlb_r[((VA >> 12) % DATA_ENTRIES) as usize].add, kept);
}

#[test]
fn flush_range_removes_the_pages_in_it_and_only_those() {
    let mut fixture = Fixture::new();
    let pages = [VA, VA + PAGE_BYTES, VA + 2 * PAGE_BYTES];
    for (frame, va) in pages.iter().enumerate() {
        fixture.map(*va, frame as u64, FULL_PERMISSION);
        for access in ACCESSES {
            translate(&mut fixture, *va, access).unwrap();
        }
    }
    fixture.cpu.flush_range(pages[1], pages[1] + 1);
    let vpn = |va: u64| va >> 12;
    let live = |fixture: &Fixture, va: u64| {
        let front = &fixture.cpu.front;
        let data = (vpn(va) % DATA_ENTRIES) as usize;
        (front.tlb_r[data].tag == vpn(va), front.tlb_w[data].tag == vpn(va), front.exec_generation(va) != 0)
    };
    assert_eq!(live(&fixture, pages[0]), (true, true, true));
    assert_eq!(live(&fixture, pages[1]), (false, false, false));
    assert_eq!(live(&fixture, pages[2]), (true, true, true));
}

#[test]
fn flush_range_also_removes_a_write_entry_that_carries_the_code_flag() {
    let mut fixture = Fixture::new();
    fixture.map(VA, DATA_FRAME, FULL_PERMISSION);
    fixture.cpu.front.mark_code(Fixture::data_host(DATA_FRAME), 1);
    translate(&mut fixture, VA, Access::Write).unwrap();
    let index = ((VA >> 12) % DATA_ENTRIES) as usize;
    assert_ne!(fixture.cpu.front.tlb_w[index].tag & values::CODE_FLAG, 0);
    fixture.cpu.flush_range(VA, VA + PAGE_BYTES);
    assert_eq!(fixture.cpu.front.tlb_w[index].tag, values::INVALID_TAG);
}

#[test]
fn flush_range_of_nothing_or_a_backwards_range_changes_nothing() {
    let mut fixture = Fixture::new();
    fixture.map(VA, DATA_FRAME, FULL_PERMISSION);
    translate(&mut fixture, VA, Access::Read).unwrap();
    fixture.cpu.flush_range(VA, VA);
    fixture.cpu.flush_range(VA + PAGE_BYTES, VA);
    assert_ne!(fixture.cpu.front.tlb_r[((VA >> 12) % DATA_ENTRIES) as usize].tag, values::INVALID_TAG);
}

#[test]
fn flush_range_covering_more_pages_than_the_exec_tlb_has_sets_flushes_everything() {
    let mut fixture = Fixture::new();
    let far = VA + (EXEC_SETS + 1) * PAGE_BYTES;
    fixture.map(far, DATA_FRAME, FULL_PERMISSION);
    translate(&mut fixture, far, Access::Read).unwrap();
    fixture.cpu.flush_range(VA, VA + (EXEC_SETS + 1) * PAGE_BYTES);
    assert!(nothing_cached(&fixture));
}

#[test]
fn flush_range_covering_exactly_as_many_pages_as_the_exec_tlb_has_sets_stays_page_by_page() {
    let mut fixture = Fixture::new();
    let far = VA + (EXEC_SETS + 1) * PAGE_BYTES;
    fixture.map(far, DATA_FRAME, FULL_PERMISSION);
    translate(&mut fixture, far, Access::Read).unwrap();
    fixture.cpu.flush_range(VA, VA + EXEC_SETS * PAGE_BYTES);
    assert_ne!(fixture.cpu.front.tlb_r[((far >> 12) % DATA_ENTRIES) as usize].tag, values::INVALID_TAG);
}

#[test]
fn retire_all_renews_the_generation_of_every_live_entry_and_skips_the_dead_ones() {
    let mut fixture = Fixture::new();
    fixture.map(VA, DATA_FRAME, FULL_PERMISSION);
    translate(&mut fixture, VA, Access::Exec).unwrap();
    let before = fixture.cpu.front.exec_generation(VA);
    fixture.cpu.retire_all();
    assert!(fixture.cpu.front.exec_generation(VA) > before);
    assert_eq!(
        fixture.cpu.front.tlb_x.iter().filter(|entry| entry.generation == 0).count(),
        fixture.cpu.front.tlb_x.len() - 1
    );
}
