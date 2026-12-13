use kwemu_mmu::Cpu;
use kwemu_mmu::arena::OP_GONE;
use kwemu_mmu::heat::{COMPILED, EMPTY_PC, NEVER};
use kwemu_mmu::table::block_set;
use kwemu_mmu::types::{BLOCK_WAYS, Block, POOL_ENTRIES, REGION_MEMBERS};
use kwemu_mmu::walk::{PAGE_BYTES, PAGE_MASK, PAGE_SHIFT};

use crate::abi::ops_of;
use crate::control::INSTRUCTION_BYTES;
use crate::dispatch::{Generics, supported};
use crate::families::branch;
use crate::host::Platform;
use crate::pool::{POOL_MASK, free_slot, holds};

const WARM_SHIFT: u32 = 2;
const NO_MEMBER: u16 = 0;

#[derive(Clone, Copy, Debug)]
pub struct Gathered {
    pub idx: [u32; REGION_MEMBERS],
    pub n: usize,
}

impl Gathered {
    #[must_use]
    pub const fn first(block: u32) -> Self {
        let mut idx = [0; REGION_MEMBERS];
        idx[0] = block;
        Self { idx, n: 1 }
    }

    #[must_use]
    pub const fn empty() -> Self {
        Self { idx: [0; REGION_MEMBERS], n: 0 }
    }

    pub fn add(&mut self, block: u32) {
        if self.idx.iter().take(self.n).any(|&member| member == block) || self.n >= REGION_MEMBERS {
            return;
        }
        self.idx[self.n] = block;
        self.n += 1;
    }
}

#[must_use]
pub fn region_limit(cpu: &Cpu) -> usize {
    usize::try_from(cpu.tail.jit.region_max).unwrap_or(usize::MAX).min(REGION_MEMBERS)
}

#[must_use]
pub fn first_supported(cpu: &Cpu, g: &Generics, block: usize) -> bool {
    ops_of(cpu, block).and_then(|ops| ops.first()).is_some_and(|op| supported(g, op))
}

#[must_use]
pub fn self_loop(cpu: &Cpu, block: usize) -> bool {
    let b = cpu.block(block);
    ops_of(cpu, block).and_then(|ops| ops.last()).is_some_and(|last| branch::self_loop(last, b))
}

#[must_use]
pub fn usable(cpu: &Cpu, g: &Generics, block: usize) -> bool {
    let b = cpu.block(block);
    b.pc != EMPTY_PC
        && b.op != OP_GONE
        && first_supported(cpu, g, block)
        && (b.state() >= COMPILED || !self_loop(cpu, block))
}

fn named_blocks(cpu: &Cpu, entry: usize) -> impl Iterator<Item = usize> + '_ {
    cpu.tail.jit.members[entry & POOL_MASK]
        .into_iter()
        .filter(|&named| named != NO_MEMBER)
        .map(|named| usize::from(named) - 1)
}

#[must_use]
pub fn find_region(cpu: &Cpu, b: &Block, limit: usize) -> Option<usize> {
    (0..POOL_ENTRIES).find(|&entry| open_region_for(cpu, b, entry, limit))
}

fn open_region_for(cpu: &Cpu, b: &Block, entry: usize, limit: usize) -> bool {
    if cpu.tail.jit.owner[entry] == 0 || cpu.tail.jit.page[entry] != b.pc >> PAGE_SHIFT {
        return false;
    }
    let mut count = 0;
    let mut live = 0;
    let mut same = true;
    for index in named_blocks(cpu, entry) {
        count += 1;
        let other = cpu.block(index);
        if !holds(other.state(), entry) {
            continue;
        }
        live += 1;
        if (other.pc ^ b.pc) >> PAGE_SHIFT == 0 {
            same = same && other.host >> PAGE_SHIFT == b.host >> PAGE_SHIFT;
        }
    }
    same && live > 0 && count < limit
}

fn current(cpu: &Cpu, block: &Block) -> bool {
    block.tgen != 0 && block.tgen == cpu.front.exec_generation(block.pc)
}

fn same_fill(cpu: &Cpu, b: &Block, c: &Block, target: u64) -> bool {
    if (target ^ b.pc) >> PAGE_SHIFT == 0 {
        c.tgen == b.tgen && c.host >> PAGE_SHIFT == b.host >> PAGE_SHIFT
    } else {
        current(cpu, c)
    }
}

#[must_use]
pub fn candidate(cpu: &Cpu, g: &Generics, b: &Block, target: u64) -> Option<u32> {
    let set = block_set(target);
    for index in set..set + BLOCK_WAYS {
        let c = cpu.block(index);
        if c.pc != target || !same_fill(cpu, b, c, target) {
            continue;
        }
        let state = c.state();
        let rejected =
            state == NEVER || state >= COMPILED || !first_supported(cpu, g, index) || self_loop(cpu, index);
        return if rejected { None } else { u32::try_from(index).ok() };
    }
    None
}

fn page_warm(cpu: &Cpu, g: &Generics, b: &Block, found: &mut Gathered, limit: usize) {
    let minimum = cpu.tail.jit.threshold >> WARM_SHIFT;
    let base = b.pc & !PAGE_MASK;
    let mut pc = base;
    while pc < base + PAGE_BYTES && found.n < limit {
        if let Some(index) = candidate(cpu, g, b, pc)
            && cpu.heat_of(index as usize) >= minimum
        {
            found.add(index);
        }
        pc += INSTRUCTION_BYTES;
    }
}

fn add_targets(
    cpu: &Cpu,
    g: &Generics,
    b: &Block,
    found: &mut Gathered,
    limit: usize,
    source: usize,
) -> bool {
    let member = cpu.block(source);
    let Some(ops) = ops_of(cpu, source) else {
        return true;
    };
    for op in ops {
        for target in branch::targets(op, member) {
            if found.n == limit {
                return false;
            }
            if let Some(index) = target.and_then(|pc| candidate(cpu, g, b, pc)) {
                found.add(index);
            }
        }
    }
    true
}

fn reuse_open_region<P: Platform>(
    platform: &mut P,
    cpu: &mut Cpu,
    g: &Generics,
    found: &mut Gathered,
    entry: usize,
) {
    let named: [u16; REGION_MEMBERS] = cpu.tail.jit.members[entry];
    for member in named {
        if member != NO_MEMBER && usable(cpu, g, usize::from(member) - 1) {
            found.add(u32::from(member) - 1);
        }
    }
    free_slot(platform, cpu, entry);
    cpu.tail.jit.grows += 1;
}

pub fn gather_region<P: Platform>(platform: &mut P, cpu: &mut Cpu, g: &Generics, block: usize) -> Gathered {
    let limit = region_limit(cpu);
    let mut found = Gathered::first(u32::try_from(block).unwrap_or(0));
    if limit <= 1 || self_loop(cpu, block) {
        return found;
    }
    let b = *cpu.block(block);
    if let Some(entry) = find_region(cpu, &b, limit) {
        reuse_open_region(platform, cpu, g, &mut found, entry);
    }
    page_warm(cpu, g, &b, &mut found, limit);
    let mut queue = 0;
    while queue < found.n && found.n < limit {
        let source = found.idx[queue] as usize;
        if !add_targets(cpu, g, &b, &mut found, limit, source) {
            return found;
        }
        queue += 1;
    }
    found
}
