use core::sync::atomic::Ordering;

use kwemu_mmu::heat::{COMPILED, NEVER, REF_BIT, SLOT_MASK};
use kwemu_mmu::types::{JitState, POOL_ENTRIES, REGION_MEMBERS};
use kwemu_mmu::{ClearCause, Cpu};

use crate::host::Platform;
use crate::module::{CAP_AVAILABLE, CAP_EAGER};
use crate::tables::fill_aes;

pub const POOL_MASK: usize = POOL_ENTRIES - 1;
const CLOCK_SWEEPS: usize = 2;
const EAGER_THRESHOLD: u32 = 1;
const MIN_THRESHOLD: u32 = 1;
const NO_GROWTH: u32 = u32::MAX;
const UNLIMITED_GROW_OPTION: u32 = 0;
const NO_MEMBER: u16 = 0;

const _: () = assert!(POOL_ENTRIES.is_power_of_two());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub threshold: u32,
    pub grow: u32,
}

#[must_use]
pub const fn holds(state: u32, entry: usize) -> bool {
    state >= COMPILED && (state & SLOT_MASK) as usize == entry
}

pub fn ask_host<P: Platform>(platform: &mut P, jit: &mut JitState, threshold: u32) {
    let caps = platform.caps();
    jit.caps = caps;
    jit.threshold = if caps & CAP_AVAILABLE == 0 {
        NEVER
    } else if caps & CAP_EAGER != 0 {
        EAGER_THRESHOLD
    } else {
        threshold.clamp(MIN_THRESHOLD, REF_BIT - 1)
    };
}

pub fn forget_host<P: Platform>(platform: &mut P, cpu: &mut Cpu, threshold: u32) {
    for entry in 0..POOL_ENTRIES {
        cpu.tail.jit.owner[entry] = 0;
        cpu.tail.jit.members[entry] = [NO_MEMBER; REGION_MEMBERS];
    }
    for block in &mut cpu.table.blocks {
        block.jx.st = NEVER;
        block.jx.hits = 0;
    }
    cpu.tail.chain.clear(ClearCause::HostReset);
    ask_host(platform, &mut cpu.tail.jit, threshold);
    platform.register(cpu);
}

pub fn init<P: Platform>(platform: &mut P, cpu: &mut Cpu, settings: Settings) {
    ask_host(platform, &mut cpu.tail.jit, settings.threshold);
    platform.register(cpu);
    cpu.tail.jit.region_max = u32::try_from(REGION_MEMBERS).unwrap_or(u32::MAX);
    cpu.tail.jit.grow_threshold =
        if settings.grow == UNLIMITED_GROW_OPTION { NO_GROWTH } else { settings.grow };
    fill_aes(&mut cpu.tail.jit.aes);
}

pub fn free_slot<P: Platform>(platform: &mut P, cpu: &mut Cpu, entry: usize) {
    let entry = entry & POOL_MASK;
    let threshold = cpu.tail.jit.threshold;
    for member in 0..REGION_MEMBERS {
        let named = cpu.tail.jit.members[entry][member];
        if named == NO_MEMBER {
            continue;
        }
        let block = cpu.block_mut(usize::from(named) - 1);
        if holds(block.state(), entry) {
            block.set_state(threshold);
            let pc = block.pc;
            cpu.tail.chain.forget(pc);
        }
        cpu.tail.jit.members[entry][member] = NO_MEMBER;
    }
    cpu.tail.jit.owner[entry] = 0;
    let slot = platform.table_slot(entry);
    platform.free(slot);
    cpu.tail.jit.frees += 1;
}

pub fn drop_member<P: Platform>(platform: &mut P, cpu: &mut Cpu, block: usize) {
    let entry = (cpu.block(block).state() & SLOT_MASK) as usize & POOL_MASK;
    let me = u16::try_from(block + 1).unwrap_or(NO_MEMBER);
    let pc = cpu.block(block).pc;
    cpu.tail.chain.forget(pc);
    cpu.block_mut(block).set_state(NEVER);
    for named in cpu.tail.jit.members[entry] {
        if named != NO_MEMBER && named != me && holds(cpu.block(usize::from(named) - 1).state(), entry) {
            return;
        }
    }
    free_slot(platform, cpu, entry);
}

pub fn release_all<P: Platform>(platform: &mut P, cpu: &mut Cpu) {
    for entry in 0..POOL_ENTRIES {
        if cpu.tail.jit.owner[entry] != 0 {
            free_slot(platform, cpu, entry);
        }
    }
}

fn referenced(cpu: &mut Cpu, entry: usize) -> bool {
    let mut any = false;
    for member in 0..REGION_MEMBERS {
        let named = cpu.tail.jit.members[entry][member];
        if named == NO_MEMBER {
            continue;
        }
        let block = cpu.block_mut(usize::from(named) - 1);
        let state = block.state();
        if holds(state, entry) && state & REF_BIT != 0 {
            block.set_state(state & !REF_BIT);
            any = true;
        }
    }
    any
}

pub fn alloc_slot<P: Platform>(platform: &mut P, cpu: &mut Cpu) -> usize {
    let mut tries = 0;
    loop {
        let entry = cpu.tail.jit.hand as usize & POOL_MASK;
        cpu.tail.jit.hand = u32::try_from((entry + 1) % POOL_ENTRIES).unwrap_or(0);
        if cpu.tail.jit.owner[entry] == 0 {
            return entry;
        }
        if referenced(cpu, entry) && tries < CLOCK_SWEEPS * POOL_ENTRIES {
            tries += 1;
            continue;
        }
        free_slot(platform, cpu, entry);
        cpu.tail.jit.evictions += 1;
        return entry;
    }
}

pub fn window_open(cpu: &Cpu) {
    cpu.head.jit_busy.store(1, Ordering::SeqCst);
}

pub fn window_close(cpu: &mut Cpu) -> bool {
    cpu.head.jit_busy.store(0, Ordering::SeqCst);
    if cpu.head.flush_all.swap(0, Ordering::SeqCst) == 0 {
        return false;
    }
    cpu.flush_all();
    true
}
