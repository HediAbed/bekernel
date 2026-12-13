use core::mem::size_of;

use kwemu_state::layout::values;

use crate::counting::count;
use crate::types::{Chain, ClearCause, Cpu, TRANSFER_PAGES, TRANSFER_SETS, TRANSFER_WAYS, Transfer};
use crate::walk::PAGE_SHIFT;

pub const INSTRUCTION_SHIFT: u32 = 2;
pub const FOLD_SHIFT: u32 = 13;
pub const SET_BYTES_SHIFT: u32 = (TRANSFER_WAYS * size_of::<Transfer>()).trailing_zeros();
pub const BLOCK_OFFSET_BITS: u32 = 24;
pub const NINSN_SHIFT: u32 = BLOCK_OFFSET_BITS;
pub const NINSN_BITS: u32 = 8;
pub const SLOT_SHIFT: u32 = NINSN_SHIFT + NINSN_BITS;
pub const SLOT_BITS: u32 = 10;
pub const INDEX_SHIFT: u32 = SLOT_SHIFT + SLOT_BITS;
pub const GENERATION_BITS: u32 = 8;
pub const GENERATION_SHIFT: u32 = u64::BITS - GENERATION_BITS;
pub const INDEX_BITS: u32 = GENERATION_SHIFT - INDEX_SHIFT;
pub const BLOCK_OFFSET_MASK: u64 = mask_of(BLOCK_OFFSET_BITS);
pub const NINSN_MASK: u64 = mask_of(NINSN_BITS);
pub const SLOT_MASK: u64 = mask_of(SLOT_BITS);
const SET_INDEX_MASK: usize = TRANSFER_SETS - 1;
const SET_MASK: u64 = SET_INDEX_MASK as u64;
const PAGE_SLOT_MASK: u64 = (TRANSFER_PAGES - 1) as u64;
const NO_PAGE: u8 = 0;
const FIRST_GENERATION: u64 = STALE_FROM;
const CLEAN: u32 = 0;
const DIRTY: u32 = 1;
pub const STALE_FROM: u64 = 1 << GENERATION_SHIFT;
const INFO_MASK: u64 = STALE_FROM - 1;

const fn mask_of(bits: u32) -> u64 {
    (1 << bits) - 1
}

const _: () = {
    assert!(TRANSFER_SETS.is_power_of_two() && TRANSFER_PAGES.is_power_of_two());
    assert!(TRANSFER_SETS <= u16::MAX as usize);
    assert!(FOLD_SHIFT > SET_BYTES_SHIFT && SET_BYTES_SHIFT > INSTRUCTION_SHIFT);
    assert!(values::CPU_SIZE_LIMIT <= 1 << BLOCK_OFFSET_BITS);
    assert!(values::MAX_BLOCK < 1 << NINSN_BITS);
    assert!(values::NPOOL <= 1 << SLOT_BITS);
    assert!(INDEX_BITS > 0 && INDEX_SHIFT + INDEX_BITS + GENERATION_BITS == u64::BITS);
};

#[must_use]
pub const fn set_of(pc: u64) -> usize {
    (((pc >> INSTRUCTION_SHIFT) ^ (pc >> FOLD_SHIFT)) & SET_MASK) as usize
}

#[must_use]
pub const fn empty_pc(set: usize) -> u64 {
    (((set + 1) & SET_INDEX_MASK) as u64) << INSTRUCTION_SHIFT
}

const fn empty_set(set: usize) -> [Transfer; TRANSFER_WAYS] {
    [Transfer { pc: empty_pc(set), info: 0 }; TRANSFER_WAYS]
}

const fn is_current(info: u64, stamp: u64) -> bool {
    info ^ stamp < STALE_FROM
}

const fn page_slot(vpn: u64) -> usize {
    (vpn & PAGE_SLOT_MASK) as usize
}

const fn fits(value: u64, bits: u32) -> bool {
    value >> bits == 0
}

#[must_use]
pub const fn pack(block_offset: u64, ninsn: u64, slot: u32, table_index: u32) -> Option<u64> {
    let (slot, index) = (slot as u64, table_index as u64);
    if !fits(block_offset, BLOCK_OFFSET_BITS)
        || !fits(ninsn, NINSN_BITS)
        || !fits(slot, SLOT_BITS)
        || !fits(index, INDEX_BITS)
    {
        return None;
    }
    Some(block_offset | ninsn << NINSN_SHIFT | slot << SLOT_SHIFT | index << INDEX_SHIFT)
}

impl Chain {
    pub fn reset(&mut self) {
        self.wipe();
        self.cur_slot = 0;
        self.stamp = FIRST_GENERATION;
        self.dirty = CLEAN;
        self.pages = [NO_PAGE; TRANSFER_PAGES];
    }

    const fn generation(&self) -> u8 {
        (self.stamp >> GENERATION_SHIFT) as u8
    }

    fn wipe(&mut self) {
        for (set, ways) in self.sets.iter_mut().enumerate() {
            *ways = empty_set(set);
        }
    }

    pub fn insert(&mut self, pc: u64, info: u64) {
        let set = set_of(pc);
        let entry = Transfer { pc, info: (info & INFO_MASK) | self.stamp };
        let ways = &mut self.sets[set];
        if ways[0] == entry {
            return;
        }
        if ways[0].pc != pc {
            ways[1] = ways[0];
        }
        ways[0] = entry;
        self.pages[page_slot(pc >> PAGE_SHIFT)] = self.generation();
        self.dirty = DIRTY;
    }

    #[must_use]
    pub fn find(&self, pc: u64) -> Option<u64> {
        let way = self.sets[set_of(pc)].iter().find(|way| way.pc == pc)?;
        is_current(way.info, self.stamp).then_some(way.info & INFO_MASK)
    }

    pub fn forget(&mut self, pc: u64) {
        let set = set_of(pc);
        let empty = empty_pc(set);
        let ways = &mut self.sets[set];
        if ways[0].pc == pc {
            ways[0] = ways[1];
            ways[1] = Transfer { pc: empty, info: 0 };
        } else if ways[1].pc == pc {
            ways[1] = Transfer { pc: empty, info: 0 };
        }
    }

    pub fn clear(&mut self, cause: ClearCause) {
        if self.dirty == CLEAN {
            return;
        }
        count(&mut self.clears[cause as usize], 1);
        self.dirty = CLEAN;
        self.stamp = self.stamp.wrapping_add(STALE_FROM);
        if self.generation() == NO_PAGE {
            self.wipe();
            self.pages = [NO_PAGE; TRANSFER_PAGES];
            self.stamp = FIRST_GENERATION;
        }
    }

    #[must_use]
    pub const fn holds_page(&self, vpn: u64) -> bool {
        self.pages[page_slot(vpn)] == self.generation()
    }

    pub fn clear_page(&mut self, vpn: u64, cause: ClearCause) {
        if self.holds_page(vpn) {
            self.clear(cause);
        }
    }
}

impl Cpu {
    pub fn remember_transfer(&mut self, block: usize, slot: u32, table_index: u32) {
        let base = core::ptr::from_ref(self).addr() as u64;
        let offset = self.block_address(block).wrapping_sub(base);
        let (pc, ninsn) = (self.block(block).pc, u64::from(self.block(block).ninsn));
        if let Some(info) = pack(offset, ninsn, slot, table_index) {
            self.tail.chain.insert(pc, info);
        }
    }

    pub fn flush_all(&mut self) {
        self.flush_all_because(ClearCause::FlushAll);
    }

    pub fn flush_all_because(&mut self, cause: ClearCause) {
        self.front.flush_all();
        self.tail.chain.clear(cause);
    }

    pub fn flush_range(&mut self, start: u64, end: u64) {
        if end <= start {
            return;
        }
        self.front.flush_range(start, end);
        let (first, last) = (start >> PAGE_SHIFT, (end - 1) >> PAGE_SHIFT);
        if last - first >= TRANSFER_PAGES as u64 || (first..=last).any(|vpn| self.tail.chain.holds_page(vpn))
        {
            self.tail.chain.clear(ClearCause::FlushRange);
        }
    }

    pub fn retire_all(&mut self) {
        count(&mut self.tail.counters.retire_all_calls, 1);
        self.front.retire_all();
        self.tail.chain.clear(ClearCause::RetireAll);
    }
}
