use kwemu_mmu::arena::{OP_GONE, reset_tenured, tenure};
use kwemu_mmu::counting::count;
use kwemu_mmu::heat::{COMPILED, NEVER, REF_BIT};
use kwemu_mmu::types::REGION_MEMBERS;
use kwemu_mmu::walk::PAGE_SHIFT;
use kwemu_mmu::{CompiledCode, Cpu, Release};
use kwemu_state::layout::values::{MEMBER_SHIFT, PAGE_CLOSED};

use crate::gather::{Gathered, first_supported, gather_region, region_limit, self_loop, usable};
use crate::host::{COMPILE_WARM, Emitted, Platform};
use crate::module::chaining;
use crate::pool::{
    POOL_MASK, Settings, alloc_slot, drop_member, forget_host, free_slot, init, release_all, window_close,
    window_open,
};

const SLICE_SHRINK_NUMERATOR: usize = 3;
const SLICE_SHRINK_DENOMINATOR: usize = 4;
const ALWAYS_DROP_ONE_AT_OR_BELOW: usize = 4;
const KIB_SHIFT: u32 = 10;
const MIN_KIB: u32 = 1;
const SLOTS_PER_RAW_WORD: u32 = 4;
const NO_MEMBER: u16 = 0;

#[derive(Debug, Default)]
pub struct Jit<P> {
    pub platform: P,
}

#[must_use]
pub fn slots_of(cpu: &Cpu, block: usize) -> u32 {
    let b = cpu.block(block);
    u32::from(b.n) + u32::from(b.ninsn).div_ceil(SLOTS_PER_RAW_WORD)
}

fn member_state(entry: usize, member: usize) -> u32 {
    let entry = u32::try_from(entry).unwrap_or(0);
    let member = u32::try_from(member).unwrap_or(0);
    COMPILED | (member << MEMBER_SHIFT) | entry
}

impl<P: Platform> Jit<P> {
    #[must_use]
    pub fn chain_index(&self, cpu: &Cpu, entry: u32) -> Option<u32> {
        chaining(cpu.tail.jit.caps).then(|| self.platform.table_slot(entry as usize))
    }

    pub fn init(&mut self, cpu: &mut Cpu, settings: Settings) {
        init(&mut self.platform, cpu, settings);
    }

    pub fn forget_host(&mut self, cpu: &mut Cpu, threshold: u32) {
        forget_host(&mut self.platform, cpu, threshold);
    }

    pub fn acquire(&mut self, cpu: &mut Cpu, block: usize) -> bool {
        let generics = self.platform.generics(cpu.tail.jit.caps);
        if !first_supported(cpu, &generics, block) {
            cpu.block_mut(block).set_state(NEVER);
            cpu.tail.jit.skips += 1;
            return false;
        }
        if cpu.front.tenured_worn() {
            reset_tenured(self, cpu);
            if cpu.block(block).op == OP_GONE {
                return true;
            }
        }
        window_open(cpu);
        let pending = cpu.head.irq_pending;
        if pending != 0 && self.platform.read_irq(pending) != 0 {
            return window_close(cpu);
        }
        let mut found = gather_region(&mut self.platform, cpu, &generics, block);
        let page = cpu.block(block).pc >> PAGE_SHIFT;
        self.install(cpu, &mut found, page, None);
        let flushed = window_close(cpu);
        flushed || cpu.block(block).op == OP_GONE
    }

    pub fn note_hot(&mut self, cpu: &mut Cpu, pool_entry: u32, block: usize) -> bool {
        let entry = pool_entry as usize & POOL_MASK;
        if cpu.tail.jit.page[entry] & PAGE_CLOSED != 0 {
            return false;
        }
        if !counted_enough(cpu, entry, block) || already_member(cpu, entry, block) {
            return false;
        }
        let generics = self.platform.generics(cpu.tail.jit.caps);
        let limit = region_limit(cpu);
        let mut found = Gathered::empty();
        for named in cpu.tail.jit.members[entry] {
            if named != NO_MEMBER && usable(cpu, &generics, usize::from(named) - 1) {
                found.add(u32::from(named) - 1);
            }
        }
        if found.n == 0 || found.n >= limit {
            cpu.tail.jit.page[entry] |= PAGE_CLOSED;
            return false;
        }
        found.add(u32::try_from(block).unwrap_or(0));
        window_open(cpu);
        let page = cpu.tail.jit.page[entry];
        self.install(cpu, &mut found, page, Some(entry));
        let flushed = window_close(cpu);
        flushed || cpu.block(block).op == OP_GONE
    }

    fn tenure_members(&mut self, cpu: &mut Cpu, found: &Gathered) {
        for &index in found.idx.iter().take(found.n) {
            let block = index as usize;
            let slots = slots_of(cpu, block);
            tenure(self, cpu, block, slots);
        }
    }

    fn keep_decoded(cpu: &Cpu, found: &mut Gathered) {
        let mut kept = 0;
        for position in 0..found.n {
            let index = found.idx[position];
            if cpu.block(index as usize).op == OP_GONE {
                continue;
            }
            found.idx[kept] = index;
            kept += 1;
        }
        found.n = kept;
    }

    fn install(&mut self, cpu: &mut Cpu, found: &mut Gathered, page: u64, grow: Option<usize>) {
        let first = found.idx[0] as usize;
        let hot = grow.is_none();
        self.tenure_members(cpu, found);
        if cpu.block(first).op == OP_GONE {
            return;
        }
        Self::keep_decoded(cpu, found);
        let Some((length, closed)) = self.emit_fitting(cpu, found, first, grow, hot) else {
            return;
        };
        if let Some(old) = grow {
            if cpu.tail.jit.owner[old] != 0 {
                free_slot(&mut self.platform, cpu, old);
            }
            cpu.tail.jit.exit_grows += 1;
        }
        let entry = alloc_slot(&mut self.platform, cpu);
        let has_home =
            found.idx.iter().take(found.n).any(|&index| cpu.block(index as usize).state() < COMPILED);
        if !has_home {
            return;
        }
        self.record_and_host_compile(cpu, found, (entry, length, page, closed), hot);
    }

    fn emit_fitting(
        &mut self,
        cpu: &mut Cpu,
        found: &mut Gathered,
        first: usize,
        grow: Option<usize>,
        hot: bool,
    ) -> Option<(usize, bool)> {
        let mut closed = false;
        let mut limit = usize::from(cpu.block(first).n);
        loop {
            let count = found.n.max(1);
            match self.platform.emit(cpu, &found.idx[..count], &mut limit) {
                Emitted::Module(length) => return Some((length, closed)),
                Emitted::Unsupported => {
                    if hot {
                        cpu.block_mut(first).set_state(NEVER);
                    }
                    cpu.tail.jit.skips += 1;
                    return None;
                }
                Emitted::Overflow => {
                    closed = true;
                    if let Some(old) = grow {
                        cpu.tail.jit.page[old] |= PAGE_CLOSED;
                        return None;
                    }
                    if !shorten(cpu, found, &mut limit, first) {
                        return None;
                    }
                }
            }
        }
    }

    fn record_and_host_compile(
        &mut self,
        cpu: &mut Cpu,
        found: &Gathered,
        placement: (usize, usize, u64, bool),
        hot: bool,
    ) {
        let (entry, length, page, mut closed) = placement;
        let first = found.idx[0] as usize;
        let size = u32::try_from(length).unwrap_or(u32::MAX);
        cpu.tail.jit.max_bytes = cpu.tail.jit.max_bytes.max(size);
        cpu.tail.jit.size[entry] = u16::try_from(length).unwrap_or(u16::MAX);
        count(&mut cpu.tail.counters.module_bytes, length as u64);
        let slot = self.platform.table_slot(entry);
        if !self.platform.compile(cpu, length, slot, COMPILE_WARM) {
            if hot {
                cpu.block_mut(first).set_state(NEVER);
            }
            cpu.tail.jit.fails += 1;
            return;
        }
        cpu.tail.jit.owner[entry] = found.idx[0] + 1;
        if found.n == 1 && self_loop(cpu, first) {
            closed = true;
        }
        if found.n >= region_limit(cpu) {
            closed = true;
        }
        cpu.tail.jit.page[entry] = page | if closed { PAGE_CLOSED } else { 0 };
        for member in 0..REGION_MEMBERS {
            let named = if member < found.n {
                u16::try_from(found.idx[member] + 1).unwrap_or(NO_MEMBER)
            } else {
                NO_MEMBER
            };
            cpu.tail.jit.members[entry][member] = named;
            if member >= found.n {
                continue;
            }
            let index = found.idx[member] as usize;
            cpu.tail.jit.member_op[entry][member] = cpu.block(index).op;
            if cpu.block(index).state() < COMPILED {
                cpu.block_mut(index).set_state(member_state(entry, member) | REF_BIT);
            }
        }
        cpu.tail.jit.members_total += found.n as u64;
        cpu.tail.jit.compiles += 1;
    }
}

fn shorten(cpu: &mut Cpu, found: &mut Gathered, limit: &mut usize, first: usize) -> bool {
    if found.n > 1 {
        found.n = if found.n > ALWAYS_DROP_ONE_AT_OR_BELOW {
            found.n * SLICE_SHRINK_NUMERATOR / SLICE_SHRINK_DENOMINATOR
        } else {
            found.n - 1
        };
        cpu.tail.jit.shortened += 1;
    } else if *limit > 1 {
        *limit = *limit * SLICE_SHRINK_NUMERATOR / SLICE_SHRINK_DENOMINATOR;
        cpu.tail.jit.shortened += 1;
    } else {
        cpu.block_mut(first).set_state(NEVER);
        cpu.tail.jit.fails += 1;
        return false;
    }
    true
}

fn counted_enough(cpu: &mut Cpu, entry: usize, block: usize) -> bool {
    let kib = (u32::from(cpu.tail.jit.size[entry]) >> KIB_SHIFT).max(MIN_KIB);
    let needed = cpu.tail.jit.grow_threshold.saturating_mul(kib);
    let b = cpu.block_mut(block);
    b.jx.hits = b.jx.hits.wrapping_add(1);
    if b.jx.hits < needed {
        return false;
    }
    b.jx.hits = 0;
    true
}

pub(crate) fn already_member(cpu: &Cpu, entry: usize, block: usize) -> bool {
    let me = u16::try_from(block + 1).unwrap_or(NO_MEMBER);
    let op = cpu.block(block).op;
    cpu.tail.jit.members[entry]
        .into_iter()
        .zip(cpu.tail.jit.member_op[entry])
        .any(|(named, recorded)| named == me && recorded == op)
}

impl<P: Platform> CompiledCode for Jit<P> {
    fn drop_member(&mut self, cpu: &mut Cpu, block: usize, _reason: Release) {
        drop_member(&mut self.platform, cpu, block);
    }

    fn release_all(&mut self, cpu: &mut Cpu) {
        release_all(&mut self.platform, cpu);
    }
}
