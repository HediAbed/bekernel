use kwemu_exec::ExecError;
use kwemu_exec::cases::{Pattern, Profile};
use kwemu_exec::families::ALL;
use kwemu_exec::testing::Machine;
use kwemu_frozen::{Digest, Random, assert_frozen};
use kwemu_state::{Access, Vector};

const WINDOW_BASE: u64 = 0x1_0000;
const PAGE_BYTES: u64 = 4096;
const CODE_ADDRESS: u64 = 0x4000;
const WORDS_PER_PATTERN: u64 = 1024;
const STATES_PER_WORD: u64 = 4;
const SEED: u64 = 0x2545_f491_4f6c_dd1d;
const FLAG_SHIFT: u32 = 28;
const FLAG_NIBBLE: u64 = 16;
const ROUNDING_SHIFT: u32 = 22;
const ROUNDING_MODES: u64 = 4;
const WINDOW_ONE_IN: u64 = 3;
const EDGE_ONE_IN: u64 = 3;
const ALIGNED_MASK: u64 = !7;
const FAULT_MARK: u64 = 0x100;
const UNPORTED_MARK: u64 = 0x200;
const FROZEN_EXECUTOR: u64 = 0xde3b_4378_cf34_0332;

fn window_value(profile: &Profile, random: &mut Random) -> u64 {
    let pages = u64::from(profile.window.writable_pages + profile.window.readonly_pages);
    let address = WINDOW_BASE + random.below(pages.max(1) * PAGE_BYTES);
    if random.below(2) == 0 { address & ALIGNED_MASK } else { address }
}

fn register_value(profile: &Profile, random: &mut Random) -> u64 {
    if random.below(WINDOW_ONE_IN) == 0 {
        return window_value(profile, random);
    }
    if random.below(EDGE_ONE_IN) == 0 && !profile.value_edges.is_empty() {
        return profile.value_edges[random.index(profile.value_edges.len())];
    }
    random.next()
}

fn vector_value(profile: &Profile, random: &mut Random) -> Vector {
    if profile.lane_patterns.is_empty() {
        return Vector::new(random.next(), random.next());
    }
    let pattern = profile.lane_patterns[random.index(profile.lane_patterns.len())];
    Vector::new(pattern, if random.below(2) == 0 { pattern } else { random.next() })
}

fn machine(profile: &Profile, random: &mut Random) -> Machine {
    let mut machine = Machine::new(WINDOW_BASE);
    let writable = usize::try_from(profile.window.writable_pages).unwrap_or_default();
    let readonly = usize::try_from(profile.window.readonly_pages).unwrap_or_default();
    machine.memory.map(writable, true).unwrap_or_default();
    machine.memory.map(readonly, false).unwrap_or_default();
    for offset in 0..((writable + readonly) as u64 * PAGE_BYTES / 8) {
        machine.memory.write_bytes(WINDOW_BASE + offset * 8, &random.next().to_le_bytes());
    }
    for register in &mut machine.regs.x {
        *register = register_value(profile, random);
    }
    machine.regs.sp = window_value(profile, random);
    machine.regs.pc = CODE_ADDRESS;
    machine.regs.nzcv = u32::try_from(random.below(FLAG_NIBBLE)).unwrap_or_default() << FLAG_SHIFT;
    machine.regs.fpcr = u32::try_from(random.below(ROUNDING_MODES)).unwrap_or_default() << ROUNDING_SHIFT;
    if profile.vectors {
        for vector in &mut machine.regs.v {
            *vector = vector_value(profile, random);
        }
    }
    machine
}

fn push_outcome(digest: &mut Digest, outcome: Result<kwemu_state::Exit, ExecError>) {
    match outcome {
        Ok(exit) => digest.push(exit as u64),
        Err(ExecError::Memory(fault)) => {
            digest.push(FAULT_MARK + fault.access as u64);
            digest.push(fault.address);
        }
        Err(ExecError::Unported(group)) => digest.push(UNPORTED_MARK + group as u64),
    }
}

fn push_machine(digest: &mut Digest, machine: &mut Machine, pages: u64) {
    for slot in machine.regs.slots_ref() {
        digest.push(*slot);
    }
    digest.push(u64::from(machine.hart.trap));
    digest.push(machine.hart.trap_value);
    digest.push(machine.hart.reservation);
    digest.push(machine.hart.reservation_value);
    digest.push(u64::from(machine.private.exclusive_size));
    digest.push(machine.private.exclusive_second);
    digest.push(machine.memory.stores);
    digest.push(machine.memory.last_invalidation.unwrap_or_default());
    let (probe, access) = machine.memory.last_probe.unwrap_or((0, Access::Read));
    digest.push(probe);
    digest.push(access as u64);
    let length = usize::try_from(pages * PAGE_BYTES).unwrap_or_default();
    digest.push_bytes(machine.memory.bytes(WINDOW_BASE, length).unwrap_or_default());
}

fn run_pattern(digest: &mut Digest, pattern: &Pattern, profile: &Profile, random: &mut Random) {
    let count = pattern.word_count();
    let stride = (count / WORDS_PER_PATTERN).max(1);
    let words = count.min(WORDS_PER_PATTERN);
    let pages = u64::from(profile.window.writable_pages + profile.window.readonly_pages);
    for step in 0..words {
        let word = pattern.word_at(step * stride);
        digest.push(u64::from(word));
        for _ in 0..STATES_PER_WORD {
            let mut machine = machine(profile, random);
            push_outcome(digest, machine.run(word));
            push_machine(digest, &mut machine, pages);
        }
    }
}

fn digest_of_every_family() -> u64 {
    let mut digest = Digest::new();
    let mut random = Random::new(SEED);
    for family in ALL {
        digest.push_bytes(family.name.as_bytes());
        for pattern in family.patterns {
            run_pattern(&mut digest, pattern, &family.profile, &mut random);
        }
    }
    digest.finish()
}

#[test]
fn every_family_still_executes_its_generated_words_as_it_did() {
    assert_frozen("executor", digest_of_every_family(), FROZEN_EXECUTOR);
}
