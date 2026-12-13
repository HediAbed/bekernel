use core::fmt;

use kwemu_state::Access;
use kwemu_state::layout::values;

use crate::fast::dtlb_index;
use crate::host::Host;
use crate::table::exec_pair;
use crate::types::{Chain, ClearCause, Cpu, CpuHead, MemFront, Stat, Tlb, XTLB_ENTRIES, XTLB_WAYS, XTlb};

#[expect(clippy::cast_possible_truncation, reason = "the page shift is a small constant")]
pub const PAGE_SHIFT: u32 = values::PAGE_SHIFT as u32;
pub const PAGE_BYTES: u64 = 1 << PAGE_SHIFT;
pub const PAGE_MASK: u64 = PAGE_BYTES - 1;
const VIRTUAL_ADDRESS_BITS: u32 = 48;
const LEVELS: u32 = 4;
const INDEX_BITS: u32 = 9;
const INDEX_MASK: u64 = (1 << INDEX_BITS) - 1;
const ENTRY_BYTES: u64 = 8;
const FLUSH_RANGE_LIMIT: u64 = values::EXEC_TLB_SETS as u64;
const LEAF: u64 = pte::READABLE | pte::WRITABLE | pte::EXECUTABLE;
const WRITE_WITHOUT_READ: u64 = pte::READABLE | pte::WRITABLE;
const READ_NEEDS: u64 = pte::READABLE | pte::USER | pte::ACCESSED;
const WRITE_NEEDS: u64 = pte::WRITABLE | pte::USER | pte::ACCESSED | pte::DIRTY;
const EXEC_NEEDS: u64 = pte::EXECUTABLE | pte::USER | pte::ACCESSED;

pub mod pte {
    pub const VALID: u64 = 1;
    pub const READABLE: u64 = 1 << 1;
    pub const WRITABLE: u64 = 1 << 2;
    pub const EXECUTABLE: u64 = 1 << 3;
    pub const USER: u64 = 1 << 4;
    pub const ACCESSED: u64 = 1 << 6;
    pub const DIRTY: u64 = 1 << 7;
    pub const FRAME_SHIFT: u32 = 10;
    pub const FRAME_MASK: u64 = (1 << 44) - 1;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageFault;

impl fmt::Display for PageFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("page fault")
    }
}

impl core::error::Error for PageFault {}

pub struct Mmu<'a, H: Host> {
    pub(crate) head: &'a CpuHead,
    pub(crate) front: &'a mut MemFront,
    pub(crate) chain: &'a mut Chain,
    pub(crate) host: &'a mut H,
}

impl<H: Host> fmt::Debug for Mmu<'_, H> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Mmu").field("pgd", &self.head.pgd).finish_non_exhaustive()
    }
}

const fn needs(access: Access) -> u64 {
    match access {
        Access::Read => READ_NEEDS,
        Access::Write => WRITE_NEEDS,
        Access::Exec => EXEC_NEEDS,
    }
}

const fn permits(entry: u64, access: Access) -> bool {
    entry & needs(access) == needs(access) && entry & WRITE_WITHOUT_READ != pte::WRITABLE
}

const fn walk_stat(access: Access) -> Stat {
    match access {
        Access::Read => Stat::WalksR,
        Access::Write => Stat::WalksW,
        Access::Exec => Stat::WalksX,
    }
}

const fn frame_of(entry: u64) -> u64 {
    ((entry >> pte::FRAME_SHIFT) & pte::FRAME_MASK) << PAGE_SHIFT
}

impl MemFront {
    pub const fn fault(&mut self, va: u64, access: Access) -> PageFault {
        self.fault_addr = va;
        self.fault_access = access as u32;
        self.stats.bump(Stat::Faults);
        PageFault
    }

    pub const fn new_generation(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }

    fn fill_read(&mut self, va: u64, add: u64) {
        self.tlb_r[dtlb_index(va)] = Tlb { tag: va >> PAGE_SHIFT, add };
    }

    fn fill_write(&mut self, va: u64, host: u64, add: u64) {
        let vpn = va >> PAGE_SHIFT;
        let tag = if self.is_marked(host) { vpn | values::CODE_FLAG } else { vpn };
        self.tlb_w[dtlb_index(va)] = Tlb { tag, add };
    }

    fn fill_exec(&mut self, va: u64, add: u64) {
        let way = exec_pair(va);
        if self.tlb_x[way].tag != values::INVALID_TAG {
            self.tlb_x[way + 1] = self.tlb_x[way];
        }
        let generation = self.new_generation();
        self.tlb_x[way] = XTlb { tag: va >> PAGE_SHIFT, add, generation, flags: 0 };
    }

    fn fill(&mut self, va: u64, host: u64, access: Access) {
        let add = host.wrapping_sub((va >> PAGE_SHIFT) << PAGE_SHIFT);
        match access {
            Access::Read => self.fill_read(va, add),
            Access::Write => self.fill_write(va, host, add),
            Access::Exec => self.fill_exec(va, add),
        }
        self.stats.bump(walk_stat(access));
    }

    pub(crate) fn flush_all(&mut self) {
        self.stats.bump(Stat::Flushes);
        for entry in &mut self.tlb_r {
            entry.tag = values::INVALID_TAG;
        }
        for entry in &mut self.tlb_w {
            entry.tag = values::INVALID_TAG;
        }
        for entry in &mut self.tlb_x {
            entry.tag = values::INVALID_TAG;
            entry.generation = 0;
        }
    }

    fn flush_page(&mut self, vpn: u64) {
        let data = dtlb_index(vpn << PAGE_SHIFT);
        if self.tlb_r[data].tag == vpn {
            self.tlb_r[data].tag = values::INVALID_TAG;
        }
        if self.tlb_w[data].tag & !values::CODE_FLAG == vpn {
            self.tlb_w[data].tag = values::INVALID_TAG;
        }
        let first = exec_pair(vpn << PAGE_SHIFT);
        for entry in &mut self.tlb_x[first..first + XTLB_WAYS] {
            if entry.tag == vpn {
                entry.tag = values::INVALID_TAG;
                entry.generation = 0;
            }
        }
    }

    pub(crate) fn flush_range(&mut self, start: u64, end: u64) {
        if end <= start {
            return;
        }
        let first = start >> PAGE_SHIFT;
        let last = (end - 1) >> PAGE_SHIFT;
        if last - first >= FLUSH_RANGE_LIMIT {
            return self.flush_all();
        }
        let mut vpn = first;
        loop {
            self.flush_page(vpn);
            if vpn == last {
                break;
            }
            vpn += 1;
        }
    }

    pub(crate) fn retire_all(&mut self) {
        for index in 0..XTLB_ENTRIES {
            if self.tlb_x[index].generation != 0 {
                self.tlb_x[index].generation = self.new_generation();
            }
        }
    }

    #[must_use]
    pub fn exec_mapping(&self, pc: u64) -> Option<(u64, u64)> {
        let vpn = pc >> PAGE_SHIFT;
        let way = exec_pair(pc);
        self.tlb_x[way..way + XTLB_WAYS]
            .iter()
            .find(|entry| entry.tag == vpn)
            .map(|entry| (entry.generation, pc.wrapping_add(entry.add)))
    }

    #[must_use]
    pub fn exec_generation(&self, pc: u64) -> u64 {
        let vpn = pc >> PAGE_SHIFT;
        let way = exec_pair(pc);
        let (first, second) = (&self.tlb_x[way], &self.tlb_x[way + 1]);
        if first.tag == vpn {
            first.generation
        } else if second.tag == vpn {
            second.generation
        } else {
            0
        }
    }
}

impl<'a, H: Host> Mmu<'a, H> {
    pub fn new(head: &'a CpuHead, front: &'a mut MemFront, chain: &'a mut Chain, host: &'a mut H) -> Self {
        Self { head, front, chain, host }
    }

    pub fn of(cpu: &'a mut Cpu, host: &'a mut H) -> Self {
        Self { head: &cpu.head, front: &mut cpu.front, chain: &mut cpu.tail.chain, host }
    }

    fn entry_at(&self, table: u64, index: u64) -> u64 {
        let address = self.head.phys_base.wrapping_add(table).wrapping_add(index * ENTRY_BYTES);
        self.host.read::<u64>(address)
    }

    fn leaf_entry(&self, va: u64) -> Option<u64> {
        if va >> VIRTUAL_ADDRESS_BITS != 0 {
            return None;
        }
        let mut table = self.head.pgd;
        let mut level = LEVELS - 1;
        loop {
            let entry = self.entry_at(table, (va >> (PAGE_SHIFT + INDEX_BITS * level)) & INDEX_MASK);
            if entry & pte::VALID == 0 {
                return None;
            }
            if entry & LEAF != 0 {
                return (level == 0).then_some(entry);
            }
            if level == 0 {
                return None;
            }
            table = frame_of(entry);
            level -= 1;
        }
    }

    #[inline(never)]
    pub fn translate(&mut self, va: u64, access: Access) -> Result<u64, PageFault> {
        let Some(entry) = self.leaf_entry(va) else {
            return Err(self.front.fault(va, access));
        };
        if !permits(entry, access) {
            return Err(self.front.fault(va, access));
        }
        let host = self.head.phys_base.wrapping_add(frame_of(entry));
        self.front.fill(va, host, access);
        Ok(host)
    }

    #[must_use]
    pub fn host_page_of(&self, va: u64) -> Option<u64> {
        let vpn = va >> PAGE_SHIFT;
        let way = exec_pair(va);
        for entry in &self.front.tlb_x[way..way + XTLB_WAYS] {
            if entry.tag == vpn {
                return Some((vpn << PAGE_SHIFT).wrapping_add(entry.add));
            }
        }
        let read = self.front.tlb_r[dtlb_index(va)];
        if read.tag == vpn {
            return Some((vpn << PAGE_SHIFT).wrapping_add(read.add));
        }
        self.leaf_entry(va).map(|entry| self.head.phys_base.wrapping_add(frame_of(entry)))
    }

    pub fn read_host(&mut self, va: u64) -> Result<u64, PageFault> {
        let entry = self.front.tlb_r[dtlb_index(va)];
        if entry.tag == va >> PAGE_SHIFT {
            return Ok(va.wrapping_add(entry.add));
        }
        self.translate(va, Access::Read).map(|page| page.wrapping_add(va & PAGE_MASK))
    }

    pub fn exec_host(&mut self, va: u64) -> Result<u64, PageFault> {
        let vpn = va >> PAGE_SHIFT;
        let way = exec_pair(va);
        for entry in &self.front.tlb_x[way..way + XTLB_WAYS] {
            if entry.tag == vpn {
                return Ok(va.wrapping_add(entry.add));
            }
        }
        self.translate(va, Access::Exec).map(|page| page.wrapping_add(va & PAGE_MASK))
    }

    pub fn write_host(&mut self, va: u64, len: u64) -> Result<u64, PageFault> {
        let vpn = va >> PAGE_SHIFT;
        let index = dtlb_index(va);
        let tag = self.front.tlb_w[index].tag;
        if tag == vpn {
            return Ok(va.wrapping_add(self.front.tlb_w[index].add));
        }
        if tag != vpn | values::CODE_FLAG {
            self.translate(va, Access::Write)?;
        }
        let entry = self.front.tlb_w[index];
        let host = va.wrapping_add(entry.add);
        if entry.tag & values::CODE_FLAG != 0 {
            self.front.stats.bump(Stat::CodeStores);
            let store = self.front.code_store(host, len);
            if store.retired {
                self.chain.clear(ClearCause::CodeStore);
            }
            if !store.marked {
                self.front.tlb_w[index].tag = vpn;
            }
        }
        Ok(host)
    }

    pub fn probe(&mut self, va: u64, access: Access) -> Result<(), PageFault> {
        match access {
            Access::Read => self.read_host(va).map(drop),
            Access::Write => {
                let known = self.front.tlb_w[dtlb_index(va)].tag & !values::CODE_FLAG == va >> PAGE_SHIFT;
                if known { Ok(()) } else { self.translate(va, Access::Write).map(drop) }
            }
            Access::Exec => self.exec_host(va).map(drop),
        }
    }

    pub fn ic_invalidate(&mut self, va: u64) {
        let vpn = va >> PAGE_SHIFT;
        let way = exec_pair(va);
        for index in way..way + XTLB_WAYS {
            if self.front.tlb_x[index].tag == vpn && self.front.tlb_x[index].generation != 0 {
                self.front.tlb_x[index].generation = self.front.new_generation();
            }
        }
        let marked = self.host_page_of(va).filter(|&page| self.front.is_marked(page));
        if let Some(page) = marked {
            self.front.retire_page(page);
        }
        if marked.is_some() {
            self.chain.clear(ClearCause::InvalidateMarkedPage);
        } else {
            self.chain.clear_page(vpn, ClearCause::InvalidateHeldPage);
        }
        self.front.smc = 1;
    }
}

impl MemFront {
    fn retire_page(&mut self, page: u64) {
        for index in 0..XTLB_ENTRIES {
            let entry = self.tlb_x[index];
            let host = (entry.tag << PAGE_SHIFT).wrapping_add(entry.add);
            if entry.generation != 0 && entry.tag != values::INVALID_TAG && host == page {
                self.tlb_x[index].generation = self.new_generation();
            }
        }
    }
}
