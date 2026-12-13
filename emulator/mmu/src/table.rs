#![expect(clippy::inline_always)]

use kwemu_state::layout::values;

use core::mem::size_of;

use crate::arena::{OP_GONE, reset_nursery};
use crate::counting::{COUNTING, count};
use crate::heat::{COMPILED, EMPTY_PC, NEVER, SLOT_MASK};
use crate::hooks::{BlockHooks, CompiledCode, LookupError, Release};
use crate::host::Host;
use crate::types::{
    BLOCK_ENTRIES, BLOCK_SETS, BLOCK_WAYS, Block, Cpu, POOL_ENTRIES, REGION_MEMBERS, Stat, XTLB_WAYS,
};
use crate::walk::{Mmu, PAGE_MASK, PageFault};

pub const BLOCK_INDEX_MASK: usize = BLOCK_ENTRIES - 1;
const BLOCK_BYTES: u64 = size_of::<Block>() as u64;
const BLOCK_SHIFT: u32 = BLOCK_BYTES.trailing_zeros();
const BLOCK_ODD_FACTOR: u64 = BLOCK_BYTES >> BLOCK_SHIFT;
const INVERSE_REFINEMENTS: u32 = 5;
const NEWTON_TWO: u64 = 2;
const BLOCK_ODD_INVERSE: u64 = modular_inverse(BLOCK_ODD_FACTOR);

const fn modular_inverse(odd: u64) -> u64 {
    let mut inverse = odd;
    let mut round = 0;
    while round < INVERSE_REFINEMENTS {
        inverse = inverse.wrapping_mul(NEWTON_TWO.wrapping_sub(odd.wrapping_mul(inverse)));
        round += 1;
    }
    inverse
}

const _: () = assert!(BLOCK_ODD_FACTOR.wrapping_mul(BLOCK_ODD_INVERSE) == 1);
const _: () = assert!(BLOCK_ODD_FACTOR << BLOCK_SHIFT == BLOCK_BYTES);

const SET_MASK: u64 = (BLOCK_SETS - 1) as u64;
const INSTRUCTION_SHIFT: u32 = 2;
const FOLD_SHIFT: u32 = INSTRUCTION_SHIFT + BLOCK_SETS.trailing_zeros();
const NO_MEMBER: u16 = 0;
const EXEC_SET_MASK: u64 = (values::EXEC_TLB_SETS - 1) as u64;

const _: () = assert!(BLOCK_ENTRIES == BLOCK_SETS * BLOCK_WAYS);
const _: () = assert!(BLOCK_SETS.is_power_of_two() && values::EXEC_TLB_SETS.is_power_of_two());

#[inline(always)]
#[must_use]
pub const fn block_set(pc: u64) -> usize {
    (((pc >> INSTRUCTION_SHIFT) ^ (pc >> FOLD_SHIFT)) & SET_MASK) as usize * BLOCK_WAYS
}

#[inline(always)]
#[must_use]
pub const fn exec_pair(pc: u64) -> usize {
    ((pc >> values::PAGE_SHIFT) & EXEC_SET_MASK) as usize * XTLB_WAYS
}

impl Cpu {
    #[inline(always)]
    #[must_use]
    pub fn block(&self, index: usize) -> &Block {
        &self.table.blocks[index & BLOCK_INDEX_MASK]
    }

    #[inline(always)]
    pub fn block_mut(&mut self, index: usize) -> &mut Block {
        &mut self.table.blocks[index & BLOCK_INDEX_MASK]
    }

    #[must_use]
    pub fn block_address(&self, index: usize) -> u64 {
        core::ptr::from_ref(self.block(index)).addr() as u64
    }

    #[inline(always)]
    #[must_use]
    pub fn block_index_at(&self, address: u64) -> usize {
        let base = core::ptr::from_ref(&self.table.blocks).addr() as u64;
        let offset = address.wrapping_sub(base) >> BLOCK_SHIFT;
        (offset.wrapping_mul(BLOCK_ODD_INVERSE) as usize) & BLOCK_INDEX_MASK
    }

    #[inline(always)]
    #[must_use]
    pub fn lookup_hit(&self, pc: u64) -> Option<usize> {
        let first = block_set(pc);
        let way = self.table.blocks[first..first + BLOCK_WAYS].iter().position(|block| block.pc == pc)?;
        let index = first + way;
        let generation = self.table.blocks[index].tgen;
        let pair = exec_pair(pc);
        let current = generation == self.front.tlb_x[pair].generation
            || generation == self.front.tlb_x[pair + 1].generation;
        current.then_some(index)
    }
}

#[derive(Clone, Copy, Debug)]
struct Target {
    pc: u64,
    host: u64,
    generation: u64,
}

fn revalidate<H: Host, B: BlockHooks<H>>(
    host: &H,
    cpu: &mut Cpu,
    set: usize,
    target: &Target,
) -> Option<usize> {
    for index in set..set + BLOCK_WAYS {
        let block = cpu.block(index);
        if block.pc == target.pc
            && block.host == target.host
            && block.op != OP_GONE
            && B::validate(host, cpu, block)
        {
            let mask = block.mask;
            cpu.front.stats.bump(Stat::Revalidated);
            cpu.block_mut(index).tgen = target.generation;
            cpu.front.mark_code(target.host & !PAGE_MASK, mask);
            return Some(index);
        }
    }
    None
}

fn revalidate_member<H: Host, B: BlockHooks<H>>(host: &H, cpu: &mut Cpu, index: usize, entry: usize) {
    let block = cpu.block(index);
    let state = block.state();
    if state < COMPILED || (state & SLOT_MASK) as usize != entry || block.op == OP_GONE {
        return;
    }
    let Some((generation, host_address)) = cpu.front.exec_mapping(block.pc) else {
        return;
    };
    if block.tgen == generation || block.host != host_address || !B::validate(host, cpu, block) {
        return;
    }
    let (mask, page) = (block.mask, host_address & !PAGE_MASK);
    cpu.front.stats.bump(Stat::Revalidated);
    cpu.block_mut(index).tgen = generation;
    cpu.front.mark_code(page, mask);
}

fn revalidate_region<H: Host, B: BlockHooks<H>>(host: &H, cpu: &mut Cpu, entered: usize) {
    let state = cpu.block(entered).state();
    if state < COMPILED {
        return;
    }
    let entry = (state & SLOT_MASK) as usize % POOL_ENTRIES;
    for member in 0..REGION_MEMBERS {
        let named = cpu.tail.jit.members[entry][member];
        if named != NO_MEMBER && usize::from(named) - 1 != entered {
            revalidate_member::<H, B>(host, cpu, usize::from(named) - 1, entry);
        }
    }
}

fn way_to_replace(cpu: &mut Cpu, set: usize, pc: u64) -> usize {
    if let Some(held) = (set..set + BLOCK_WAYS).find(|&index| cpu.block(index).pc == pc) {
        return held;
    }
    let way = cpu.victim(set);
    cpu.rotate_victim(set);
    set + way
}

fn count_replacement(cpu: &mut Cpu, index: usize, pc: u64) {
    if !COUNTING {
        return;
    }
    let held = cpu.block(index).pc;
    if held != EMPTY_PC && held != pc {
        count(&mut cpu.tail.counters.block_replaced, 1);
    }
}

fn inherited_heat(cpu: &Cpu, index: usize, target: &Target) -> u32 {
    let block = cpu.block(index);
    if block.pc == target.pc && block.host == target.host && block.state() < COMPILED {
        block.state()
    } else {
        NEVER
    }
}

fn drop_compiled<J: CompiledCode>(jit: &mut J, cpu: &mut Cpu, index: usize) {
    if cpu.block(index).state() >= COMPILED {
        count(&mut cpu.tail.counters.block_evicted, 1);
        jit.drop_member(cpu, index, Release::Other);
    }
}

fn decode_into<H: Host, B: BlockHooks<H>, J: CompiledCode>(
    host: &H,
    jit: &mut J,
    cpu: &mut Cpu,
    set: usize,
    target: &Target,
) -> usize {
    cpu.front.stats.bump(Stat::Decoded);
    let index = way_to_replace(cpu, set, target.pc);
    count_replacement(cpu, index, target.pc);
    if cpu.front.ops_used + B::MAX_SLOTS as u64 > cpu.front.nursery {
        reset_nursery(cpu);
    }
    let heat = inherited_heat(cpu, index, target);
    drop_compiled(jit, cpu, index);
    let mut block = B::decode(host, cpu, target.pc, target.host);
    block.tgen = target.generation;
    cpu.new_block(&mut block);
    if heat != NEVER {
        block.set_state(heat);
    }
    let mask = block.mask;
    *cpu.block_mut(index) = block;
    cpu.front.mark_code(target.host & !PAGE_MASK, mask);
    index
}

#[inline(never)]
pub fn lookup_slow<H: Host, B: BlockHooks<H>, J: CompiledCode>(
    host: &mut H,
    jit: &mut J,
    cpu: &mut Cpu,
    pc: u64,
) -> Result<usize, LookupError> {
    if !B::check(pc) {
        return Err(LookupError::Misaligned);
    }
    cpu.front.stats.bump(Stat::LookupsSlow);
    let address = Mmu::of(cpu, host).exec_host(pc).map_err(|PageFault| LookupError::PageFault)?;
    let target = Target { pc, host: address, generation: cpu.front.exec_generation(pc) };
    let set = block_set(pc);
    if let Some(index) = revalidate::<H, B>(host, cpu, set, &target) {
        revalidate_region::<H, B>(host, cpu, index);
        return Ok(index);
    }
    Ok(decode_into::<H, B, J>(host, jit, cpu, set, &target))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abi::boxed_cpu;

    const PC: u64 = 0x4000_1230;
    const GENERATION: u64 = 77;
    const OTHER_GENERATION: u64 = 91;
    const INSTRUCTION_BYTES: u64 = 4;
    const PAGE_STRIDE: u64 = 0x1000;
    const IGNORED_BIT: u32 = FOLD_SHIFT + BLOCK_SETS.trailing_zeros();

    fn place(cpu: &mut Cpu, index: usize, pc: u64, generation: u64) {
        cpu.table.blocks[index].pc = pc;
        cpu.table.blocks[index].tgen = generation;
    }

    fn fill(cpu: &mut Cpu, pc: u64, ways: [u64; 2]) {
        let pair = exec_pair(pc);
        cpu.front.tlb_x[pair].generation = ways[0];
        cpu.front.tlb_x[pair + 1].generation = ways[1];
    }

    #[test]
    fn a_block_is_found_in_any_way_when_it_carries_either_exec_generation() {
        let mut cpu = boxed_cpu();
        let set = block_set(PC);
        fill(&mut cpu, PC, [GENERATION, OTHER_GENERATION]);
        for way in 0..BLOCK_WAYS {
            for generation in [GENERATION, OTHER_GENERATION] {
                for other in 0..BLOCK_WAYS {
                    place(&mut cpu, set + other, PC ^ (PAGE_STRIDE * (other as u64 + 1)), GENERATION);
                }
                place(&mut cpu, set + way, PC, generation);
                assert_eq!(cpu.lookup_hit(PC), Some(set + way));
            }
        }
    }

    #[test]
    fn a_stale_generation_or_another_pc_misses() {
        let mut cpu = boxed_cpu();
        let set = block_set(PC);
        fill(&mut cpu, PC, [GENERATION, OTHER_GENERATION]);
        place(&mut cpu, set, PC, GENERATION + OTHER_GENERATION);
        for way in 1..BLOCK_WAYS {
            place(&mut cpu, set + way, PC + INSTRUCTION_BYTES * way as u64, GENERATION);
        }
        assert_eq!(cpu.lookup_hit(PC), None);
    }

    #[test]
    fn the_address_of_every_block_maps_back_to_its_index_by_the_multiplicative_inverse() {
        let cpu = boxed_cpu();
        for index in 0..BLOCK_ENTRIES {
            assert_eq!(cpu.block_index_at(cpu.block_address(index)), index);
        }
    }

    #[test]
    fn an_index_past_the_table_wraps_instead_of_panicking() {
        let mut cpu = boxed_cpu();
        cpu.block_mut(BLOCK_ENTRIES + 3).pc = PC;
        assert_eq!(cpu.block(3).pc, PC);
    }

    #[test]
    fn the_set_folds_bits_two_to_fourteen_with_bits_fifteen_to_twenty_seven_and_ignores_the_rest() {
        assert_eq!(block_set(0), 0);
        assert_eq!(block_set(INSTRUCTION_BYTES), BLOCK_WAYS);
        assert_eq!(block_set(1 << FOLD_SHIFT), BLOCK_WAYS);
        assert_eq!(block_set(PC), block_set(PC | (1 << IGNORED_BIT)));
        assert_ne!(block_set(PC), block_set(PC ^ (1 << (IGNORED_BIT - 1))));
    }

    #[test]
    fn consecutive_instructions_reach_consecutive_sets_across_every_set() {
        let sets: std::collections::BTreeSet<usize> =
            (0..BLOCK_SETS as u64).map(|step| block_set(step * INSTRUCTION_BYTES)).collect();
        assert_eq!(sets.len(), BLOCK_SETS);
    }
}
