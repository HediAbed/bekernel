use kwemu_state::layout::values;

use crate::types::{MARK_ENTRIES, MemFront};
use crate::walk::{PAGE_MASK, PAGE_SHIFT};

const CHUNK_SHIFT: u32 = 6;
const LAST_CHUNK: u64 = 63;
const CHUNK_INDEX_MASK: u64 = 63;
const MARK_INDEX_MASK: u64 = (MARK_ENTRIES - 1) as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeStore {
    pub retired: bool,
    pub marked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scan {
    None,
    Page,
    Slot,
}

#[must_use]
pub const fn chunk_mask(offset: u64, len: u64) -> u64 {
    let low = (offset >> CHUNK_SHIFT) & CHUNK_INDEX_MASK;
    let high = (offset.wrapping_add(len).wrapping_sub(1) >> CHUNK_SHIFT) & CHUNK_INDEX_MASK;
    let top = if high == LAST_CHUNK { u64::MAX } else { (1_u64 << (high + 1)) - 1 };
    top & !((1_u64 << low) - 1)
}

const fn mark_index(host_page: u64) -> usize {
    ((host_page >> PAGE_SHIFT) & MARK_INDEX_MASK) as usize
}

const fn host_of(tag: u64, add: u64) -> u64 {
    (tag << PAGE_SHIFT).wrapping_add(add)
}

impl MemFront {
    #[must_use]
    pub fn is_marked(&self, host: u64) -> bool {
        let page = host & !PAGE_MASK;
        let mark = &self.marks[mark_index(page)];
        mark.mask != 0 && (mark.key == page | 1 || mark.key == values::MARK_WILD)
    }

    pub fn mark_chunks(&mut self, page: u64, mask: u64) -> Scan {
        let key = page | 1;
        let slot = &mut self.marks[mark_index(page)];
        let was = slot.mask;
        if slot.key == key {
            slot.mask |= mask;
            return if was == 0 { Scan::Page } else { Scan::None };
        }
        if slot.key == values::MARK_WILD {
            slot.mask |= mask;
            return if was == 0 { Scan::Slot } else { Scan::None };
        }
        if slot.key == 0 || was == 0 {
            slot.key = key;
            slot.mask = mask;
            return Scan::Page;
        }
        slot.key = values::MARK_WILD;
        slot.mask |= mask;
        Scan::Slot
    }

    pub fn mark_code(&mut self, page: u64, mask: u64) {
        match self.mark_chunks(page, mask) {
            Scan::None => {}
            Scan::Page => self.flag_writes_where(|host| host == page),
            Scan::Slot => self.flag_writes_where(|host| mark_index(host) == mark_index(page)),
        }
    }

    fn flag_writes_where(&mut self, selected: impl Fn(u64) -> bool) {
        for entry in &mut self.tlb_w {
            if entry.tag != values::INVALID_TAG
                && entry.tag & values::CODE_FLAG == 0
                && selected(host_of(entry.tag, entry.add))
            {
                entry.tag |= values::CODE_FLAG;
            }
        }
    }

    pub fn code_store(&mut self, host: u64, len: u64) -> CodeStore {
        let page = host & !PAGE_MASK;
        let index = mark_index(page);
        let key = self.marks[index].key;
        if key != page | 1 && key != values::MARK_WILD {
            return CodeStore { retired: false, marked: false };
        }
        let bits = chunk_mask(host & PAGE_MASK, len);
        let retired = self.marks[index].mask & bits != 0;
        if retired {
            self.marks[index].mask &= !bits;
            self.retire_matching(key, page);
            self.smc = 1;
        }
        CodeStore { retired, marked: self.marks[index].mask != 0 }
    }

    fn retire_matching(&mut self, key: u64, page: u64) {
        for index in 0..self.tlb_x.len() {
            let entry = self.tlb_x[index];
            if entry.generation != 0 && (key == values::MARK_WILD || host_of(entry.tag, entry.add) == page) {
                self.tlb_x[index].generation = self.new_generation();
            }
        }
    }

    pub fn clear_marks(&mut self) {
        for mark in &mut self.marks {
            mark.key = 0;
        }
        for mark in &mut self.marks {
            mark.mask = 0;
        }
    }

    pub fn flag_marked_writes(&mut self) {
        for index in 0..self.tlb_w.len() {
            let entry = self.tlb_w[index];
            if entry.tag != values::INVALID_TAG
                && entry.tag & values::CODE_FLAG == 0
                && self.is_marked(host_of(entry.tag, entry.add))
            {
                self.tlb_w[index].tag |= values::CODE_FLAG;
            }
        }
    }
}
