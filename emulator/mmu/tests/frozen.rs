use kwemu_frozen::{Digest, Random, assert_frozen};
use kwemu_mmu::arena::{NO_TGEN, reset_cache, reset_nursery, reset_tenured, tenure};
use kwemu_mmu::heat::{COMPILED, EMPTY_PC, NEVER};
use kwemu_mmu::table::lookup_slow;
use kwemu_mmu::testing::{DATA_FRAMES, FULL_PERMISSION, Fixture, VecHost};
use kwemu_mmu::walk::pte;
use kwemu_mmu::{Block, BlockHooks, CompiledCode, Cpu, Host, Release, Slot};
use kwemu_state::Access;

const SEED: u64 = 0x9e37_79b9_7f4a_7c15;
const CACHE_SEED: u64 = 0x2545_f491_4f6c_dd1d;
const PAGE: u64 = 4096;
const VIRTUAL_PAGES: u64 = 24;
const VIRTUAL_BASE: u64 = 0x4000_0000;
const VIRTUAL_STRIDE: u64 = 0x20_1000;
const MEMORY_OPERATIONS: u64 = 1_000_000;
const STATE_EVERY: u64 = 64;
const WIDTHS: [u64; 4] = [1, 2, 4, 8];
const ACCESSES: [Access; 3] = [Access::Read, Access::Write, Access::Exec];
const PERMISSIONS: [u64; 6] = [
    FULL_PERMISSION,
    FULL_PERMISSION & !pte::WRITABLE,
    FULL_PERMISSION & !pte::DIRTY,
    FULL_PERMISSION & !pte::USER,
    FULL_PERMISSION & !pte::ACCESSED,
    FULL_PERMISSION & !pte::READABLE,
];
const MAP_ONE_IN: u64 = 6;
const UNMAP_ONE_IN: u64 = 20;
const FLUSH_ONE_IN: u64 = 40;
const RANGE_FLUSH_PAGES: u64 = 4;
const OPERATION_KINDS: u64 = 7;
const CACHE_OPERATIONS: u64 = 200_000;
const COLLIDING_PAGES: u64 = 6;
const CODE: u64 = 0x4000_0100;
const SAME_SET_STRIDE: u64 = 1 << 30;
const SLOTS_PER_BLOCK: u64 = 2;
const MAX_SLOTS: usize = 8;
const NURSERY: u64 = 32;
const RING: u64 = 8;
const THRESHOLD: u32 = 1000;
const WORD_BYTES: u64 = 4;
const MISALIGNMENT: u64 = 2;
const WORDS: [u32; 3] = [0xd503_201f, 0xd503_203f, 0x9100_0400];
const CHUNK_SHIFT: u32 = 6;
const FROZEN_MEMORY: u64 = 0x1d2b_e2b7_ecc8_f27a;
const FROZEN_CACHE: u64 = 0x590c_e032_b490_e602;

fn push_text(digest: &mut Digest, value: &impl core::fmt::Debug) {
    digest.push_bytes(format!("{value:?}").as_bytes());
}

fn virtual_page(index: u64) -> u64 {
    VIRTUAL_BASE + index * VIRTUAL_STRIDE
}

fn push_translation_state(digest: &mut Digest, fixture: &Fixture) {
    let front = &fixture.cpu.front;
    digest.push(front.generation);
    digest.push(front.fault_addr);
    for entry in front.tlb_r.iter().chain(front.tlb_w.iter()) {
        digest.push(entry.tag);
        digest.push(entry.add);
    }
    for entry in &front.tlb_x {
        digest.push(entry.tag);
        digest.push(entry.add);
        digest.push(entry.generation);
        digest.push(entry.flags);
    }
    digest.push(fixture.host.faults as u64);
    digest.push_bytes(&fixture.host.memory);
}

fn memory_operation(fixture: &mut Fixture, random: &mut Random, digest: &mut Digest) {
    let page = random.below(VIRTUAL_PAGES);
    let address = virtual_page(page) + random.below(PAGE);
    match random.below(OPERATION_KINDS) {
        0 => {
            let frame = random.below(DATA_FRAMES);
            let flags = PERMISSIONS[random.index(PERMISSIONS.len())];
            fixture.map(virtual_page(page), frame, flags);
        }
        1 => {
            if random.below(MAP_ONE_IN) == 0 {
                fixture.map_entry(virtual_page(page), 0, 0);
            } else {
                let access = ACCESSES[random.index(ACCESSES.len())];
                push_text(digest, &fixture.mmu().translate(address, access));
            }
        }
        2 => push_text(digest, &fixture.mmu().load_slow(address, WIDTHS[random.index(WIDTHS.len())])),
        3 => {
            let value = random.next();
            push_text(digest, &fixture.mmu().store_slow(address, WIDTHS[random.index(WIDTHS.len())], value));
        }
        4 => push_text(digest, &fixture.mmu().fetch(address & !(WORD_BYTES - 1))),
        5 => {
            let values = [random.next(), random.next(), random.next(), random.next()];
            push_text(
                digest,
                &fixture.mmu().store_lanes(address, WIDTHS[random.index(WIDTHS.len())], &values),
            );
        }
        _ => {
            if random.below(FLUSH_ONE_IN) == 0 {
                fixture.cpu.flush_all();
            } else if random.below(UNMAP_ONE_IN) == 0 {
                let start = virtual_page(page);
                fixture.cpu.flush_range(start, start + RANGE_FLUSH_PAGES * PAGE);
            } else {
                push_text(digest, &fixture.mmu().probe(address, ACCESSES[random.index(ACCESSES.len())]));
            }
        }
    }
}

#[test]
fn memory_lookups_still_translate_load_store_and_fault_as_they_did() {
    let mut random = Random::new(SEED);
    let mut digest = Digest::new();
    let mut fixture = Fixture::new();
    for step in 0..MEMORY_OPERATIONS {
        memory_operation(&mut fixture, &mut random, &mut digest);
        if step % STATE_EVERY == 0 {
            push_translation_state(&mut digest, &fixture);
        }
    }
    push_translation_state(&mut digest, &fixture);
    assert_frozen("memory lookup", digest.finish(), FROZEN_MEMORY);
}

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
        let at = usize::try_from(start).unwrap_or_default();
        cpu.ops.slots[at] = Slot { lo: u64::from(host.read::<u32>(host_address)), hi: 0 };
        cpu.front.ops_used += SLOTS_PER_BLOCK;
        Block {
            pc,
            host: host_address,
            end_pc: pc + WORD_BYTES,
            op: u32::try_from(start).unwrap_or_default(),
            n: 1,
            ninsn: 1,
            mask: 1 << ((pc & (PAGE - 1)) >> CHUNK_SHIFT),
            ..Block::default()
        }
    }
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

fn colliding(index: u64) -> u64 {
    CODE + index * SAME_SET_STRIDE
}

fn cache_world() -> (Fixture, Recorder) {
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
    for index in 0..COLLIDING_PAGES {
        fixture.map(colliding(index) & !(PAGE - 1), index, FULL_PERMISSION);
        fixture.host.write::<u32>(Fixture::data_host(index) + (colliding(index) & (PAGE - 1)), WORDS[0]);
    }
    (fixture, Recorder::default())
}

fn push_block(digest: &mut Digest, block: &Block) {
    for word in [block.pc, block.tgen, block.host, block.end_pc, block.mask, u64::from(block.op)] {
        digest.push(word);
    }
    digest.push(u64::from(block.state()));
}

fn push_cache_state(digest: &mut Digest, fixture: &Fixture, jit: &Recorder) {
    let cpu = &fixture.cpu;
    for word in [cpu.front.ops_used, cpu.front.ten_head, cpu.front.ten_tail, cpu.front.generation] {
        digest.push(word);
    }
    for block in &cpu.table.blocks {
        push_block(digest, block);
    }
    digest.push_bytes(&cpu.table.victim);
    for (block, reason) in &jit.dropped {
        digest.push(*block as u64);
        push_text(digest, reason);
    }
    digest.push(u64::from(jit.released));
}

fn cache_operation(world: &mut (Fixture, Recorder), random: &mut Random, digest: &mut Digest) {
    let (fixture, jit) = world;
    let index = random.below(COLLIDING_PAGES);
    let pc = colliding(index) + random.below(PAGE / WORD_BYTES) * WORD_BYTES % (PAGE / 2);
    match random.below(OPERATION_KINDS) {
        0..=2 => {
            let result = lookup_slow::<VecHost, Fake, Recorder>(&mut fixture.host, jit, &mut fixture.cpu, pc);
            push_text(digest, &result);
            if let Ok(block) = result {
                push_block(digest, fixture.cpu.block(block));
                if random.below(MAP_ONE_IN) == 0 {
                    fixture.cpu.block_mut(block).set_state(COMPILED);
                    tenure(
                        jit,
                        &mut fixture.cpu,
                        block,
                        1 + u32::try_from(random.below(3)).unwrap_or_default(),
                    );
                }
            }
        }
        3 => {
            let rewritten = WORDS[random.index(WORDS.len())];
            let at = Fixture::data_host(index) + (pc & (PAGE - 1));
            fixture.host.write::<u32>(at, rewritten);
            fixture.cpu.flush_all();
        }
        4 => fixture.cpu.flush_all(),
        5 => match random.below(FLUSH_ONE_IN) {
            0 => reset_cache(jit, &mut fixture.cpu),
            1 => reset_tenured(jit, &mut fixture.cpu),
            2 => reset_nursery(&mut fixture.cpu),
            3 => push_text(
                digest,
                &lookup_slow::<VecHost, Fake, Recorder>(
                    &mut fixture.host,
                    jit,
                    &mut fixture.cpu,
                    pc + MISALIGNMENT,
                ),
            ),
            _ => push_text(
                digest,
                &lookup_slow::<VecHost, Fake, Recorder>(&mut fixture.host, jit, &mut fixture.cpu, pc),
            ),
        },
        _ => fixture.map(colliding(index) & !(PAGE - 1), random.below(DATA_FRAMES), FULL_PERMISSION),
    }
}

#[test]
fn the_block_table_and_its_caches_still_behave_as_they_did() {
    let mut random = Random::new(CACHE_SEED);
    let mut digest = Digest::new();
    let mut world = cache_world();
    for step in 0..CACHE_OPERATIONS {
        cache_operation(&mut world, &mut random, &mut digest);
        if step % STATE_EVERY == 0 {
            push_cache_state(&mut digest, &world.0, &world.1);
        }
    }
    push_cache_state(&mut digest, &world.0, &world.1);
    assert_frozen("block table and caches", digest.finish(), FROZEN_CACHE);
}
