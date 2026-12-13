#![expect(clippy::inline_always)]

use kwemu_state::field::{WORD_BITS, low_word};
use kwemu_state::layout::values;

use crate::heat::{COMPILED, EMPTY_PC, word_of};
use crate::hooks::{CompiledCode, Release};
use crate::types::{ClearCause, Cpu, MemFront, Slot, Stat};
use crate::walk::PAGE_MASK;

pub const OP_GONE: u32 = word_of(values::OP_GONE);
pub const NO_TGEN: u64 = values::NO_TGEN;
pub const NO_BLOCK: u32 = u32::MAX;
const TEN_RENUMBER: u64 = values::TEN_RENUMBER as u64;

impl MemFront {
    #[inline(always)]
    #[must_use]
    pub fn op_index(&self, op: u64) -> usize {
        let nursery = self.nursery;
        let position = if op < nursery { op } else { nursery + ((op - nursery) & self.ten_mask) };
        usize::try_from(position).unwrap_or(usize::MAX)
    }

    #[must_use]
    pub const fn tenured_worn(&self) -> bool {
        self.ten_head >= TEN_RENUMBER
    }

    const fn ring_size(&self) -> u64 {
        self.ten_mask.wrapping_add(1)
    }
}

fn record_of(block: u32, size: u32) -> Slot {
    Slot { lo: u64::from(block) | u64::from(size) << WORD_BITS, hi: 0 }
}

const fn size_of_record(record: Slot) -> u64 {
    record.lo >> WORD_BITS
}

const fn block_of_record(record: Slot) -> u32 {
    low_word(record.lo)
}

impl Cpu {
    fn record_at(&self, at: u64) -> Slot {
        self.ops.slots[self.front.op_index(at)]
    }

    fn write_record(&mut self, at: u64, block: u32, size: u64) {
        let index = self.front.op_index(at);
        self.ops.slots[index] = record_of(block, u32::try_from(size).unwrap_or(u32::MAX));
    }

    fn owns_ring_record(&self, block: usize) -> bool {
        u64::from(self.block(block).op) == self.front.ten_tail.wrapping_add(1)
    }

    fn forget_ops(&mut self, block: usize) {
        let entry = self.block_mut(block);
        entry.op = OP_GONE;
        entry.tgen = NO_TGEN;
    }
}

fn evict<J: CompiledCode>(jit: &mut J, cpu: &mut Cpu, block: usize) {
    if cpu.block(block).state() >= COMPILED {
        jit.drop_member(cpu, block, Release::Ring);
        let threshold = cpu.threshold();
        cpu.block_mut(block).set_state(threshold);
    }
}

fn make_room<J: CompiledCode>(jit: &mut J, cpu: &mut Cpu, need: u64) {
    #[cfg(feature = "invariants")]
    assert!(need <= cpu.front.ring_size(), "a record is larger than the ring");
    while cpu.front.ten_head.wrapping_add(need).wrapping_sub(cpu.front.ten_tail) > cpu.front.ring_size() {
        let record = cpu.record_at(cpu.front.ten_tail);
        if block_of_record(record) != NO_BLOCK {
            let block = block_of_record(record) as usize;
            if cpu.owns_ring_record(block) {
                evict(jit, cpu, block);
                cpu.forget_ops(block);
            }
        }
        cpu.front.ten_tail = cpu.front.ten_tail.wrapping_add(size_of_record(record));
    }
}

fn copy_slots(cpu: &mut Cpu, from: usize, to: usize, count: usize) {
    let (nursery, ring) = cpu.ops.slots.split_at_mut(to);
    for (target, source) in ring.iter_mut().zip(&nursery[from..from + count]) {
        *target = *source;
    }
}

pub fn tenure<J: CompiledCode>(jit: &mut J, cpu: &mut Cpu, block: usize, slots: u32) {
    if u64::from(cpu.block(block).op) >= cpu.front.nursery {
        return;
    }
    let need = u64::from(slots) + 1;
    let size = cpu.front.ring_size();
    let at = cpu.front.ten_head.wrapping_sub(cpu.front.nursery) & cpu.front.ten_mask;
    if at + need > size {
        pad_to_end(jit, cpu, size - at);
    }
    make_room(jit, cpu, need);
    let head = cpu.front.ten_head;
    cpu.write_record(head, u32::try_from(block).unwrap_or(NO_BLOCK), need);
    let from = cpu.front.op_index(u64::from(cpu.block(block).op));
    let to = cpu.front.op_index(head.wrapping_add(1));
    copy_slots(cpu, from, to, slots as usize);
    cpu.front.ten_head = head.wrapping_add(need);
    cpu.block_mut(block).op = u32::try_from(head.wrapping_add(1)).unwrap_or(OP_GONE);
}

fn pad_to_end<J: CompiledCode>(jit: &mut J, cpu: &mut Cpu, padding: u64) {
    make_room(jit, cpu, padding);
    let head = cpu.front.ten_head;
    cpu.write_record(head, NO_BLOCK, padding);
    cpu.front.ten_head = head.wrapping_add(padding);
}

pub fn reset_cache<J: CompiledCode>(jit: &mut J, cpu: &mut Cpu) {
    jit.release_all(cpu);
    cpu.tail.chain.clear(ClearCause::CacheReset);
    for block in &mut cpu.table.blocks {
        block.pc = EMPTY_PC;
        block.tgen = NO_TGEN;
    }
    cpu.front.clear_marks();
    cpu.front.ops_used = 0;
    cpu.front.ten_head = cpu.front.nursery;
    cpu.front.ten_tail = cpu.front.nursery;
}

#[inline(never)]
pub fn reset_nursery(cpu: &mut Cpu) {
    cpu.tail.chain.clear(ClearCause::NurseryReset);
    let Cpu { front, table, .. } = cpu;
    front.stats.bump(Stat::Resets);
    front.clear_marks();
    for block in &mut table.blocks {
        if block.pc == EMPTY_PC || block.op == OP_GONE {
            continue;
        }
        if u64::from(block.op) < front.nursery {
            #[cfg(feature = "invariants")]
            assert!(block.state() < COMPILED, "a compiled block has its ops in the nursery");
            block.op = OP_GONE;
            block.tgen = NO_TGEN;
        } else {
            let _ = front.mark_chunks(block.host & !PAGE_MASK, block.mask);
        }
    }
    front.flag_marked_writes();
    front.ops_used = 0;
}

pub fn reset_tenured<J: CompiledCode>(jit: &mut J, cpu: &mut Cpu) {
    jit.release_all(cpu);
    cpu.tail.chain.clear(ClearCause::TenuredReset);
    let nursery = cpu.front.nursery;
    for block in &mut cpu.table.blocks {
        if block.pc == EMPTY_PC || block.op == OP_GONE {
            continue;
        }
        if u64::from(block.op) >= nursery {
            block.op = OP_GONE;
            block.tgen = NO_TGEN;
        }
    }
    cpu.front.ten_head = nursery;
    cpu.front.ten_tail = nursery;
}
