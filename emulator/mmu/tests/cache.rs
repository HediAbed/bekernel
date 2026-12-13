#![allow(clippy::unwrap_used)]

use kwemu_mmu::arena::{NO_BLOCK, NO_TGEN, OP_GONE, reset_cache, reset_nursery, reset_tenured, tenure};
use kwemu_mmu::heat::{COMPILED, EMPTY_PC, NEVER};
use kwemu_mmu::table::{block_set, lookup_slow};
use kwemu_mmu::testing::{FULL_PERMISSION, Fixture, VecHost};
use kwemu_mmu::types::BLOCK_WAYS;
use kwemu_mmu::{Block, BlockHooks, CompiledCode, Cpu, Host, LookupError, Release, Slot, Stat};
use kwemu_state::layout::values;

const CODE: u64 = 0x4000_0100;
const SAME_SET_STRIDE: u64 = 1 << 30;
const UPPER_HALF_BIT: u64 = 1 << 14;
const SLOTS_PER_BLOCK: u64 = 2;
const MAX_SLOTS: usize = 8;
const NURSERY: u64 = 32;
const RING: u64 = 8;
const THRESHOLD: u32 = 1000;
const PAGE: u64 = 4096;
const WORD_BYTES: u64 = 4;
const WORD: u32 = 0xd503_201f;
const OTHER_WORD: u32 = 0xd503_203f;
const CHUNK_SHIFT: u32 = 6;

struct Fake;

impl BlockHooks<VecHost> for Fake {
    const MAX_SLOTS: usize = MAX_SLOTS;

    fn check(pc: u64) -> bool {
        pc.is_multiple_of(WORD_BYTES)
    }

    fn validate(host: &VecHost, cpu: &Cpu, block: &Block) -> bool {
        let at = cpu.front.op_index(u64::from(block.op));
        u64::from(host.read::<u32>(block.host)) == cpu.ops.slots[at].lo
    }

    fn decode(host: &VecHost, cpu: &mut Cpu, pc: u64, host_address: u64) -> Block {
        let start = cpu.front.ops_used;
        let at = usize::try_from(start).unwrap();
        cpu.ops.slots[at] = Slot { lo: u64::from(host.read::<u32>(host_address)), hi: 0 };
        cpu.front.ops_used += SLOTS_PER_BLOCK;
        Block {
            pc,
            host: host_address,
            end_pc: pc + 4,
            op: u32::try_from(start).unwrap(),
            n: 1,
            ninsn: 1,
            mask: 1 << ((pc & (PAGE - 1)) >> CHUNK_SHIFT),
            ..Block::default()
        }
    }
}

fn colliding(index: u64) -> u64 {
    CODE + index * SAME_SET_STRIDE
}

#[derive(Debug, Default)]
struct Recorder {
    dropped: Vec<(usize, Release)>,
    released: u32,
}

impl CompiledCode for Recorder {
    fn drop_member(&mut self, cpu: &mut Cpu, block: usize, reason: Release) {
        self.dropped.push((block, reason));
        cpu.block_mut(block).set_state(NEVER);
    }

    fn release_all(&mut self, _cpu: &mut Cpu) {
        self.released += 1;
    }
}

struct World {
    fixture: Fixture,
    jit: Recorder,
}

impl World {
    fn new() -> Self {
        let mut fixture = Fixture::new();
        fixture.cpu.front.nursery = NURSERY;
        fixture.cpu.front.ten_mask = RING - 1;
        fixture.cpu.front.ten_head = NURSERY;
        fixture.cpu.front.ten_tail = NURSERY;
        fixture.cpu.tail.jit.threshold = THRESHOLD;
        for block in &mut fixture.cpu.table.blocks {
            block.pc = EMPTY_PC;
            block.tgen = NO_TGEN;
        }
        Self { fixture, jit: Recorder::default() }
    }

    fn map_page(&mut self, va: u64, frame: u64) {
        self.fixture.map(va & !(PAGE - 1), frame, FULL_PERMISSION);
    }

    fn write(&mut self, va: u64, frame: u64, word: u32) {
        self.fixture.host.write::<u32>(Fixture::data_host(frame) + (va & (PAGE - 1)), word);
    }

    fn with_pages(count: u64) -> Self {
        let mut world = Self::new();
        for index in 0..count {
            let pc = colliding(index);
            world.map_page(pc, index);
            world.write(pc, index, WORD);
        }
        world
    }

    fn look(&mut self, pc: u64) -> Result<usize, LookupError> {
        lookup_slow::<VecHost, Fake, Recorder>(
            &mut self.fixture.host,
            &mut self.jit,
            &mut self.fixture.cpu,
            pc,
        )
    }

    fn cpu(&mut self) -> &mut Cpu {
        &mut self.fixture.cpu
    }

    fn ways(&self, pc: u64) -> [Block; BLOCK_WAYS] {
        let set = block_set(pc);
        core::array::from_fn(|way| *self.fixture.cpu.block(set + way))
    }

    fn victim_byte(&self, pc: u64) -> u8 {
        self.fixture.cpu.table.victim[block_set(pc) / BLOCK_WAYS]
    }

    fn decoded(&self) -> u64 {
        self.fixture.cpu.front.stats.counters[Stat::Decoded as usize]
    }

    fn revalidated(&self) -> u64 {
        self.fixture.cpu.front.stats.counters[Stat::Revalidated as usize]
    }

    fn replaced(&self) -> u64 {
        self.fixture.cpu.tail.counters.block_replaced
    }

    fn fill_set(&mut self) -> [usize; BLOCK_WAYS] {
        core::array::from_fn(|way| self.look(colliding(way as u64)).unwrap())
    }

    fn set_states(&mut self, states: [u32; BLOCK_WAYS]) {
        let set = block_set(CODE);
        for (way, state) in states.into_iter().enumerate() {
            self.cpu().block_mut(set + way).set_state(state);
        }
    }
}

#[test]
fn a_misaligned_pc_is_rejected_before_anything_is_touched() {
    let mut world = World::with_pages(1);
    assert_eq!(world.look(CODE + 2), Err(LookupError::Misaligned));
    assert_eq!(world.cpu().front.ops_used, 0);
    assert_eq!(world.fixture.cpu.front.tlb_x.iter().filter(|entry| entry.generation != 0).count(), 0);
}

#[test]
fn an_unmapped_pc_faults_and_records_where() {
    let mut world = World::new();
    assert_eq!(world.look(CODE), Err(LookupError::PageFault));
    assert_eq!(world.fixture.cpu.front.fault_addr, CODE);
    assert_eq!(world.cpu().front.ops_used, 0);
}

#[test]
fn new_blocks_take_the_ways_from_the_victim_byte_on_and_the_byte_advances_only_then() {
    let mut world = World::with_pages(BLOCK_WAYS as u64);
    let set = block_set(CODE);
    for way in 0..BLOCK_WAYS {
        assert_eq!(usize::from(world.victim_byte(CODE)), way);
        assert_eq!(world.look(colliding(way as u64)), Ok(set + way));
    }
    assert_eq!(usize::from(world.victim_byte(CODE)), 0);
    assert_eq!(world.look(colliding(1)), Ok(set + 1));
    assert_eq!(usize::from(world.victim_byte(CODE)), 0);
}

#[test]
fn five_blocks_on_one_set_keep_four_findable_and_the_fifth_evicts_the_one_the_policy_names() {
    let mut world = World::with_pages(BLOCK_WAYS as u64 + 1);
    let set = block_set(CODE);
    let first_four = world.fill_set();
    assert_eq!(first_four, [set, set + 1, set + 2, set + 3]);
    let decoded = world.decoded();
    for (way, &index) in first_four.iter().enumerate() {
        assert_eq!(world.look(colliding(way as u64)), Ok(index));
    }
    assert_eq!(world.decoded(), decoded);
    assert_eq!(world.replaced(), 0);
    assert_eq!(world.look(colliding(BLOCK_WAYS as u64)), Ok(set));
    assert_eq!(world.decoded(), decoded + 1);
    assert_eq!(world.replaced(), 1);
    let held: Vec<u64> = world.ways(CODE).iter().map(|block| block.pc).collect();
    assert_eq!(held, vec![colliding(BLOCK_WAYS as u64), colliding(1), colliding(2), colliding(3)]);
}

#[test]
fn a_block_that_is_still_trusted_costs_nothing_but_a_retired_one_is_revalidated_in_place() {
    let mut world = World::with_pages(1);
    let set = block_set(CODE);
    assert_eq!(world.look(CODE), Ok(set));
    let used = world.cpu().front.ops_used;
    world.cpu().flush_all();
    assert_eq!(world.look(CODE), Ok(set));
    assert_eq!(world.cpu().front.ops_used, used);
    let generation = world.cpu().front.exec_generation(CODE);
    assert_eq!(world.cpu().block(set).tgen, generation);
    assert_eq!(world.victim_byte(CODE), 1);
}

#[test]
fn rewritten_code_is_decoded_again_in_the_same_way_and_keeps_its_countdown() {
    let mut world = World::with_pages(1);
    let set = block_set(CODE);
    assert_eq!(world.look(CODE), Ok(set));
    let progress = THRESHOLD - 17;
    world.cpu().block_mut(set).set_state(progress);
    world.write(CODE, 0, OTHER_WORD);
    world.cpu().flush_all();
    let victim = world.victim_byte(CODE);
    assert_eq!(world.look(CODE), Ok(set));
    assert_eq!(world.victim_byte(CODE), victim);
    let block = *world.cpu().block(set);
    assert_eq!(block.state(), progress);
    assert_eq!(world.cpu().ops.slots[usize::try_from(block.op).unwrap()].lo, u64::from(OTHER_WORD));
}

#[test]
fn the_same_pc_on_another_host_page_is_decoded_again_and_starts_counting_afresh() {
    let mut world = World::with_pages(1);
    let set = block_set(CODE);
    assert_eq!(world.look(CODE), Ok(set));
    world.cpu().block_mut(set).set_state(THRESHOLD - 5);
    world.map_page(CODE, 9);
    world.write(CODE, 9, WORD);
    world.cpu().flush_all();
    assert_eq!(world.look(CODE), Ok(set));
    assert_eq!(world.cpu().block(set).state(), THRESHOLD);
    assert_eq!(world.cpu().block(set).host, Fixture::data_host(9) + (CODE & (PAGE - 1)));
}

#[test]
fn a_new_block_replaces_the_way_with_least_progress_and_one_survivor_loses_half_of_its_progress() {
    let mut world = World::with_pages(BLOCK_WAYS as u64 + 1);
    let set = block_set(CODE);
    world.fill_set();
    world.set_states([THRESHOLD - 600, THRESHOLD - 200, THRESHOLD - 400, THRESHOLD - 300]);
    assert_eq!(world.look(colliding(BLOCK_WAYS as u64)), Ok(set + 1));
    let states: Vec<u32> = (0..BLOCK_WAYS).map(|way| world.cpu().block(set + way).state()).collect();
    assert_eq!(states, vec![THRESHOLD - 600, THRESHOLD, THRESHOLD - 400 + 400 / 2, THRESHOLD - 300]);
}

#[test]
fn only_the_first_counting_survivor_after_the_victim_is_halved() {
    let mut world = World::with_pages(BLOCK_WAYS as u64 + 1);
    let set = block_set(CODE);
    world.fill_set();
    world.set_states([THRESHOLD - 100, COMPILED | 3, NEVER, THRESHOLD - 700]);
    assert_eq!(world.look(colliding(BLOCK_WAYS as u64)), Ok(set + 2));
    assert_eq!(world.cpu().block(set + 3).state(), THRESHOLD - 700 + 700 / 2);
    assert_eq!(world.cpu().block(set).state(), THRESHOLD - 100);
    assert_eq!(world.cpu().block(set + 1).state(), COMPILED | 3);
}

#[test]
fn a_tie_goes_to_the_way_the_victim_byte_names() {
    let mut world = World::with_pages(BLOCK_WAYS as u64 + 1);
    let set = block_set(CODE);
    world.fill_set();
    world.set_states([THRESHOLD - 300; BLOCK_WAYS]);
    let named = usize::from(world.victim_byte(CODE));
    assert_eq!(world.look(colliding(BLOCK_WAYS as u64)), Ok(set + named));
    assert_eq!(world.victim_byte(CODE) as usize, (named + 1) % BLOCK_WAYS);
}

#[test]
fn the_tie_rotation_starts_at_the_named_way_and_wraps_around() {
    let mut world = World::with_pages(BLOCK_WAYS as u64 + 1);
    let set = block_set(CODE);
    world.fill_set();
    world.set_states([THRESHOLD - 300, THRESHOLD - 300, THRESHOLD - 900, THRESHOLD - 900]);
    world.cpu().table.victim[set / BLOCK_WAYS] = 2;
    assert_eq!(world.look(colliding(BLOCK_WAYS as u64)), Ok(set));
}

#[test]
fn a_compiled_block_outranks_a_counting_one_and_a_never_block_ranks_below_a_counting_one() {
    let mut world = World::with_pages(BLOCK_WAYS as u64 + 2);
    let set = block_set(CODE);
    world.fill_set();
    world.set_states([COMPILED | 3, COMPILED | 4, COMPILED | 5, 1]);
    assert_eq!(world.look(colliding(BLOCK_WAYS as u64)), Ok(set + 3));
    world.set_states([THRESHOLD - 1, NEVER, COMPILED | 1, THRESHOLD - 1]);
    assert_eq!(world.look(colliding(BLOCK_WAYS as u64 + 1)), Ok(set + 1));
    assert_eq!(world.jit.dropped, Vec::new());
}

#[test]
fn an_empty_way_is_taken_before_a_never_block_even_when_the_byte_names_the_other() {
    let mut world = World::with_pages(BLOCK_WAYS as u64);
    let set = block_set(CODE);
    for way in 0..BLOCK_WAYS - 1 {
        world.look(colliding(way as u64)).unwrap();
        world.cpu().block_mut(set + way).set_state(NEVER);
    }
    world.cpu().table.victim[set / BLOCK_WAYS] = 0;
    assert_eq!(world.look(colliding(BLOCK_WAYS as u64 - 1)), Ok(set + BLOCK_WAYS - 1));
    assert_eq!(world.replaced(), 0);
    assert_eq!(world.cpu().block(set).state(), NEVER);
}

#[test]
fn replacing_a_compiled_block_drops_its_code_before_the_new_block_is_decoded() {
    let mut world = World::with_pages(BLOCK_WAYS as u64 + 1);
    let set = block_set(CODE);
    world.fill_set();
    world.set_states([COMPILED | 5, COMPILED | 6, COMPILED | 7, COMPILED | 8]);
    let named = usize::from(world.victim_byte(CODE));
    world.look(colliding(BLOCK_WAYS as u64)).unwrap();
    assert_eq!(world.jit.dropped, vec![(set + named, Release::Other)]);
    assert_eq!(world.cpu().block(set + named).state(), THRESHOLD);
}

#[test]
fn rewritten_code_aliased_at_every_way_of_a_set_is_decoded_again_in_each_way() {
    let mut world = World::new();
    let set = block_set(CODE);
    for way in 0..BLOCK_WAYS {
        world.map_page(colliding(way as u64), 0);
    }
    world.write(CODE, 0, WORD);
    let indexes = world.fill_set();
    assert_eq!(indexes, [set, set + 1, set + 2, set + 3]);
    world.write(CODE, 0, OTHER_WORD);
    world.cpu().flush_all();
    let decoded = world.decoded();
    for (way, &index) in indexes.iter().enumerate() {
        assert_eq!(world.look(colliding(way as u64)), Ok(index));
        let block = *world.cpu().block(index);
        assert_eq!(world.cpu().ops.slots[usize::try_from(block.op).unwrap()].lo, u64::from(OTHER_WORD));
    }
    assert_eq!(world.decoded(), decoded + BLOCK_WAYS as u64);
    assert_eq!(world.replaced(), 0);
}

#[test]
fn a_full_nursery_is_reset_before_a_block_is_decoded_and_only_ring_blocks_survive() {
    let mut world = World::with_pages(3);
    let (first, second) = (colliding(0), colliding(1));
    let set = block_set(CODE);
    world.look(first).unwrap();
    world.look(second).unwrap();
    tenure(&mut world.jit, &mut world.fixture.cpu, set, 1);
    let ring_op = world.cpu().block(set).op;
    world.cpu().front.ops_used = NURSERY - MAX_SLOTS as u64 + 1;
    let index = world.look(CODE + 4).unwrap();
    assert_ne!(index, set);
    assert_eq!(world.cpu().block(set + 1).op, OP_GONE);
    assert_eq!(world.cpu().block(set + 1).tgen, NO_TGEN);
    assert_eq!(world.cpu().block(set).op, ring_op);
    assert_eq!(world.cpu().block(index).op, 0);
    assert_eq!(world.cpu().front.ops_used, SLOTS_PER_BLOCK);
}

#[test]
fn a_nursery_reset_marks_the_pages_of_the_blocks_that_stay() {
    let mut world = World::with_pages(2);
    let set = block_set(CODE);
    world.look(colliding(0)).unwrap();
    tenure(&mut world.jit, &mut world.fixture.cpu, set, 1);
    world.cpu().front.clear_marks();
    reset_nursery(&mut world.fixture.cpu);
    let host = world.cpu().block(set).host;
    assert!(world.cpu().front.is_marked(host));
}

#[test]
fn tenuring_copies_the_ops_numbers_the_block_after_its_record_and_is_a_no_op_the_second_time() {
    let mut world = World::with_pages(1);
    let set = block_set(CODE);
    world.look(CODE).unwrap();
    tenure(&mut world.jit, &mut world.fixture.cpu, set, 1);
    let block = *world.cpu().block(set);
    assert_eq!(u64::from(block.op), NURSERY + 1);
    assert_eq!(world.cpu().front.ten_head, NURSERY + 2);
    let slot = world.cpu().ops.slots[usize::try_from(NURSERY + 1).unwrap()];
    assert_eq!(slot.lo, u64::from(WORD));
    assert_eq!(world.cpu().ops.slots[usize::try_from(NURSERY).unwrap()].lo, set as u64 | 2 << 32);
    tenure(&mut world.jit, &mut world.fixture.cpu, set, 1);
    assert_eq!(world.cpu().block(set).op, block.op);
    assert_eq!(world.cpu().front.ten_head, NURSERY + 2);
}

#[test]
fn a_record_that_does_not_fit_before_the_ring_end_is_preceded_by_a_padding_record() {
    let mut world = World::with_pages(3);
    let (first, second) = (colliding(0), colliding(1));
    let set = block_set(CODE);
    world.look(first).unwrap();
    world.look(second).unwrap();
    let slots = 4;
    tenure(&mut world.jit, &mut world.fixture.cpu, set, slots);
    let padding_at = world.cpu().front.ten_head;
    assert_eq!(padding_at, NURSERY + u64::from(slots) + 1);
    tenure(&mut world.jit, &mut world.fixture.cpu, set + 1, slots);
    let record = world.fixture.cpu.ops.slots[world.fixture.cpu.front.op_index(padding_at)];
    assert_eq!(record.lo >> 32, RING - (u64::from(slots) + 1));
    assert_eq!(kwemu_state::field::low_word(record.lo), NO_BLOCK);
    assert_eq!(u64::from(world.cpu().block(set + 1).op), NURSERY + RING + 1);
    let ring_number = u64::from(world.fixture.cpu.block(set + 1).op);
    assert_eq!(world.fixture.cpu.front.op_index(ring_number), usize::try_from(NURSERY + 1).unwrap());
}

#[test]
fn making_room_evicts_the_oldest_records_drops_their_code_and_forgets_their_ops() {
    let mut world = World::with_pages(2);
    let set = block_set(CODE);
    world.look(colliding(0)).unwrap();
    world.look(colliding(1)).unwrap();
    let slots = 3;
    tenure(&mut world.jit, &mut world.fixture.cpu, set, slots);
    world.cpu().block_mut(set).set_state(COMPILED | 2);
    tenure(&mut world.jit, &mut world.fixture.cpu, set + 1, slots);
    assert_eq!((world.cpu().front.ten_tail, world.cpu().front.ten_head), (NURSERY, NURSERY + RING));
    world.cpu().block_mut(set + 1).op = 0;
    tenure(&mut world.jit, &mut world.fixture.cpu, set + 1, slots);
    assert_eq!(world.jit.dropped, vec![(set, Release::Ring)]);
    assert_eq!(world.cpu().block(set).op, OP_GONE);
    assert_eq!(world.cpu().block(set).tgen, NO_TGEN);
    assert_eq!(world.cpu().block(set).state(), THRESHOLD);
    let need = u64::from(slots) + 1;
    assert_eq!(world.cpu().front.ten_tail, NURSERY + need);
    assert_eq!(u64::from(world.cpu().block(set + 1).op), NURSERY + RING + 1);
}

#[test]
fn a_record_whose_block_was_tenured_again_elsewhere_is_not_evicted_with_it() {
    let mut world = World::with_pages(2);
    let set = block_set(CODE);
    world.look(colliding(0)).unwrap();
    world.look(colliding(1)).unwrap();
    tenure(&mut world.jit, &mut world.fixture.cpu, set, 2);
    world.cpu().block_mut(set).op = 0;
    tenure(&mut world.jit, &mut world.fixture.cpu, set + 1, 2);
    world.cpu().block_mut(set + 1).op = 0;
    tenure(&mut world.jit, &mut world.fixture.cpu, set + 1, 2);
    assert_eq!(world.cpu().block(set).op, 0);
    assert_eq!(world.jit.dropped, Vec::new());
}

#[test]
fn ring_numbers_map_to_ring_positions_modulo_its_size_and_nursery_numbers_are_positions() {
    let world = World::new();
    let front = &world.fixture.cpu.front;
    assert_eq!(front.op_index(5), 5);
    assert_eq!(front.op_index(NURSERY - 1), usize::try_from(NURSERY - 1).unwrap());
    assert_eq!(front.op_index(NURSERY + RING + 3), usize::try_from(NURSERY + 3).unwrap());
    assert_eq!(front.op_index(NURSERY + 2 * RING), usize::try_from(NURSERY).unwrap());
}

#[test]
fn the_tenured_numbers_are_worn_from_the_renumber_limit_on() {
    let mut world = World::new();
    world.cpu().front.ten_head = u64::try_from(kwemu_state::layout::values::TEN_RENUMBER).unwrap() - 1;
    assert!(!world.fixture.cpu.front.tenured_worn());
    world.cpu().front.ten_head += 1;
    assert!(world.fixture.cpu.front.tenured_worn());
}

#[test]
fn resetting_the_ring_forgets_every_ring_block_but_keeps_nursery_blocks_and_releases_code_first() {
    let mut world = World::with_pages(2);
    let set = block_set(CODE);
    world.look(colliding(0)).unwrap();
    world.look(colliding(1)).unwrap();
    tenure(&mut world.jit, &mut world.fixture.cpu, set, 1);
    let kept = world.cpu().block(set + 1).op;
    reset_tenured(&mut world.jit, &mut world.fixture.cpu);
    assert_eq!(world.jit.released, 1);
    assert_eq!(world.cpu().block(set).op, OP_GONE);
    assert_eq!(world.cpu().block(set).tgen, NO_TGEN);
    assert_eq!(world.cpu().block(set + 1).op, kept);
    assert_eq!((world.cpu().front.ten_head, world.cpu().front.ten_tail), (NURSERY, NURSERY));
}

#[test]
fn resetting_the_cache_empties_the_table_the_arena_the_marks_and_releases_code() {
    let mut world = World::with_pages(2);
    world.look(colliding(0)).unwrap();
    let set = block_set(CODE);
    tenure(&mut world.jit, &mut world.fixture.cpu, set, 1);
    reset_cache(&mut world.jit, &mut world.fixture.cpu);
    assert_eq!(world.jit.released, 1);
    assert!(world.fixture.cpu.table.blocks.iter().all(|block| block.pc == EMPTY_PC && block.tgen == NO_TGEN));
    assert_eq!(world.fixture.cpu.front.ops_used, 0);
    assert_eq!((world.fixture.cpu.front.ten_head, world.fixture.cpu.front.ten_tail), (NURSERY, NURSERY));
    assert!(world.fixture.cpu.front.marks.iter().all(|mark| mark.key == 0 && mark.mask == 0));
}

#[test]
fn a_block_in_exactly_the_compiled_state_outranks_a_counting_one() {
    let mut world = World::with_pages(BLOCK_WAYS as u64 + 1);
    let set = block_set(CODE);
    world.fill_set();
    world.set_states([COMPILED, COMPILED, 1, COMPILED]);
    assert_eq!(world.look(colliding(BLOCK_WAYS as u64)), Ok(set + 2));
}

#[test]
fn replacing_a_block_in_exactly_the_compiled_state_drops_its_code() {
    let mut world = World::with_pages(BLOCK_WAYS as u64 + 1);
    let set = block_set(CODE);
    world.fill_set();
    world.set_states([COMPILED; BLOCK_WAYS]);
    let named = usize::from(world.victim_byte(CODE));
    world.look(colliding(BLOCK_WAYS as u64)).unwrap();
    assert_eq!(world.jit.dropped, vec![(set + named, Release::Other)]);
}

#[test]
fn a_nursery_reset_flags_the_cached_write_entries_of_the_pages_it_marks() {
    let mut world = World::with_pages(2);
    let set = block_set(CODE);
    world.look(colliding(0)).unwrap();
    tenure(&mut world.jit, &mut world.fixture.cpu, set, 1);
    world.cpu().front.clear_marks();
    world.fixture.mmu().write_host(CODE, WORD_BYTES).unwrap();
    assert!(
        world
            .cpu()
            .front
            .tlb_w
            .iter()
            .filter(|entry| entry.tag != values::INVALID_TAG)
            .all(|entry| entry.tag & values::CODE_FLAG == 0)
    );
    reset_nursery(&mut world.fixture.cpu);
    assert!(
        world
            .cpu()
            .front
            .tlb_w
            .iter()
            .filter(|entry| entry.tag != values::INVALID_TAG)
            .any(|entry| entry.tag & values::CODE_FLAG != 0)
    );
}

#[test]
fn resetting_the_cache_empties_every_way_of_a_full_set() {
    let mut world = World::with_pages(BLOCK_WAYS as u64);
    world.fill_set();
    reset_cache(&mut world.jit, &mut world.fixture.cpu);
    assert!(world.ways(CODE).iter().all(|block| block.pc == EMPTY_PC && block.tgen == NO_TGEN));
    assert!(world.fixture.cpu.table.blocks.iter().all(|block| block.pc == EMPTY_PC));
    let decoded = world.decoded();
    let expected = block_set(CODE) + usize::from(world.victim_byte(CODE));
    assert_eq!(world.look(colliding(2)), Ok(expected));
    assert_eq!(world.decoded(), decoded + 1);
}

#[test]
fn a_retired_block_in_any_way_of_a_full_set_is_revalidated_in_place_without_a_decode() {
    let mut world = World::with_pages(BLOCK_WAYS as u64);
    let indexes = world.fill_set();
    world.cpu().flush_all();
    let (decoded, revalidated) = (world.decoded(), world.revalidated());
    for (way, &index) in indexes.iter().enumerate() {
        assert_eq!(world.look(colliding(way as u64)), Ok(index));
    }
    assert_eq!(world.decoded(), decoded);
    assert_eq!(world.revalidated(), revalidated + BLOCK_WAYS as u64);
}

#[test]
fn a_nursery_reset_forgets_the_ops_of_every_way_of_a_full_set() {
    let mut world = World::with_pages(BLOCK_WAYS as u64);
    let indexes = world.fill_set();
    reset_nursery(&mut world.fixture.cpu);
    for index in indexes {
        assert_eq!(world.cpu().block(index).op, OP_GONE);
        assert_eq!(world.cpu().block(index).tgen, NO_TGEN);
    }
}

#[test]
fn resetting_the_ring_forgets_the_ring_blocks_of_every_way_of_a_full_set() {
    let mut world = World::with_pages(BLOCK_WAYS as u64);
    let indexes = world.fill_set();
    for &index in &indexes {
        tenure(&mut world.jit, &mut world.fixture.cpu, index, 1);
    }
    reset_tenured(&mut world.jit, &mut world.fixture.cpu);
    for index in indexes {
        assert_eq!(world.cpu().block(index).op, OP_GONE);
        assert_eq!(world.cpu().block(index).tgen, NO_TGEN);
    }
}

#[test]
fn taking_an_empty_way_costs_the_counting_blocks_of_the_set_nothing() {
    let mut world = World::with_pages(BLOCK_WAYS as u64);
    let set = block_set(CODE);
    for way in 0..BLOCK_WAYS - 1 {
        world.look(colliding(way as u64)).unwrap();
        world.cpu().block_mut(set + way).set_state(THRESHOLD - 400);
    }
    assert_eq!(world.look(colliding(BLOCK_WAYS as u64 - 1)), Ok(set + BLOCK_WAYS - 1));
    for way in 0..BLOCK_WAYS - 1 {
        assert_eq!(world.cpu().block(set + way).state(), THRESHOLD - 400);
    }
}

#[test]
fn resetting_the_cache_empties_a_full_set_in_the_upper_half_of_the_table_too() {
    let mut world = World::new();
    let upper = CODE | UPPER_HALF_BIT;
    assert!(block_set(upper) >= kwemu_mmu::types::BLOCK_ENTRIES / 2);
    for way in 0..BLOCK_WAYS as u64 {
        let pc = upper + way * SAME_SET_STRIDE;
        world.map_page(pc, way);
        world.write(pc, way, WORD);
        world.look(pc).unwrap();
    }
    assert!(world.ways(upper).iter().all(|block| block.pc != EMPTY_PC));
    reset_cache(&mut world.jit, &mut world.fixture.cpu);
    assert!(world.ways(upper).iter().all(|block| block.pc == EMPTY_PC && block.tgen == NO_TGEN));
}

const POOL_ENTRY: u32 = 5;
const OTHER_POOL_ENTRY: u32 = 6;

fn compiled_region(world: &mut World, pcs: &[u64]) -> Vec<usize> {
    let blocks: Vec<usize> = pcs.iter().map(|&pc| world.look(pc).unwrap()).collect();
    for (member, &block) in blocks.iter().enumerate() {
        world.cpu().block_mut(block).set_state(COMPILED | POOL_ENTRY);
        world.cpu().tail.jit.members[POOL_ENTRY as usize][member] = u16::try_from(block + 1).unwrap();
    }
    blocks
}

fn same_page_region(world: &mut World) -> Vec<usize> {
    for step in 1..3 {
        world.write(CODE + step * WORD_BYTES, 0, WORD);
    }
    compiled_region(world, &[CODE, CODE + WORD_BYTES, CODE + 2 * WORD_BYTES])
}

#[test]
fn the_first_lookup_after_a_flush_revalidates_every_member_of_the_compiled_region_on_that_page() {
    let mut world = World::with_pages(1);
    let blocks = same_page_region(&mut world);
    world.cpu().flush_all();
    let before = world.revalidated();
    assert_eq!(world.look(CODE), Ok(blocks[0]));
    let generation = world.cpu().front.exec_generation(CODE);
    assert_ne!(generation, 0);
    assert!(blocks.iter().all(|&block| world.cpu().block(block).tgen == generation));
    assert_eq!(world.revalidated() - before, blocks.len() as u64);
}

#[test]
fn a_member_whose_instruction_changed_is_left_for_its_own_lookup() {
    let mut world = World::with_pages(1);
    let blocks = same_page_region(&mut world);
    world.cpu().flush_all();
    world.write(CODE + 2 * WORD_BYTES, 0, OTHER_WORD);
    assert_eq!(world.look(CODE), Ok(blocks[0]));
    let generation = world.cpu().front.exec_generation(CODE);
    assert_eq!(world.cpu().block(blocks[1]).tgen, generation);
    assert_ne!(world.cpu().block(blocks[2]).tgen, generation);
}

#[test]
fn a_member_on_a_page_the_exec_tlb_does_not_hold_stays_stale_and_one_it_holds_takes_its_own_generation() {
    let mut world = World::with_pages(2);
    let blocks = compiled_region(&mut world, &[CODE, colliding(1)]);
    world.cpu().flush_all();
    assert_eq!(world.look(CODE), Ok(blocks[0]));
    let stale = world.cpu().block(blocks[1]).tgen;
    assert_ne!(stale, world.cpu().front.exec_generation(CODE));
    world.cpu().flush_all();
    world.fixture.mmu().exec_host(colliding(1)).unwrap();
    assert_eq!(world.look(CODE), Ok(blocks[0]));
    let own = world.cpu().front.exec_generation(colliding(1));
    assert_ne!(own, world.cpu().front.exec_generation(CODE));
    assert_eq!(world.cpu().block(blocks[1]).tgen, own);
}

#[test]
fn only_the_members_of_the_entered_pool_entry_are_revalidated() {
    let mut world = World::with_pages(1);
    let blocks = same_page_region(&mut world);
    world.cpu().block_mut(blocks[2]).set_state(COMPILED | OTHER_POOL_ENTRY);
    world.cpu().flush_all();
    assert_eq!(world.look(CODE), Ok(blocks[0]));
    let generation = world.cpu().front.exec_generation(CODE);
    assert_eq!(world.cpu().block(blocks[1]).tgen, generation);
    assert_ne!(world.cpu().block(blocks[2]).tgen, generation);
}

#[test]
fn a_block_that_is_not_compiled_revalidates_alone() {
    let mut world = World::with_pages(1);
    for step in 1..3 {
        world.write(CODE + step * WORD_BYTES, 0, WORD);
    }
    let blocks: Vec<usize> = (0..3).map(|step| world.look(CODE + step * WORD_BYTES).unwrap()).collect();
    world.cpu().flush_all();
    let before = world.revalidated();
    assert_eq!(world.look(CODE), Ok(blocks[0]));
    assert_eq!(world.revalidated() - before, 1);
}
