use std::boxed::Box;
use std::vec::Vec;

use crate::abi::boxed_cpu;
use crate::host::{Host, Scalar};
use crate::types::Cpu;
use crate::walk::{Mmu, pte};

pub const HOST_BASE: u64 = 0x1000_0000;
pub const FRAME_BYTES: u64 = 4096;
pub const TABLE_FRAMES: u64 = 32;
pub const DATA_FRAMES: u64 = 64;
pub const FULL_PERMISSION: u64 =
    pte::VALID | pte::READABLE | pte::WRITABLE | pte::EXECUTABLE | pte::USER | pte::ACCESSED | pte::DIRTY;
const ENTRY_BYTES: u64 = 8;
const INDEX_BITS: u32 = 9;
const INDEX_MASK: u64 = (1 << INDEX_BITS) - 1;
const LEVELS: u32 = 4;
const PAGE_SHIFT: u32 = 12;

#[derive(Debug, Default)]
pub struct VecHost {
    pub base: u64,
    pub memory: Vec<u8>,
    pub faults: usize,
}

impl VecHost {
    #[must_use]
    pub fn new(base: u64, size: usize) -> Self {
        Self { base, memory: std::vec![0; size], faults: 0 }
    }

    fn range(&self, addr: u64, bytes: usize) -> Option<core::ops::Range<usize>> {
        let start = usize::try_from(addr.checked_sub(self.base)?).ok()?;
        let end = start.checked_add(bytes)?;
        (end <= self.memory.len()).then_some(start..end)
    }
}

impl Host for VecHost {
    fn read<T: Scalar>(&self, addr: u64) -> T {
        let Some(range) = self.range(addr, T::BYTES) else { return T::narrow(0) };
        let mut raw = [0_u8; core::mem::size_of::<u64>()];
        raw[..T::BYTES].copy_from_slice(&self.memory[range]);
        T::narrow(u64::from_le_bytes(raw))
    }

    fn write<T: Scalar>(&mut self, addr: u64, value: T) {
        match self.range(addr, T::BYTES) {
            Some(range) => self.memory[range].copy_from_slice(&value.widen().to_le_bytes()[..T::BYTES]),
            None => self.faults += 1,
        }
    }

    fn read_irq(&self, addr: u64) -> u32 {
        self.read::<u32>(addr)
    }

    fn read_epoch(&self, addr: u64) -> u64 {
        self.read::<u64>(addr)
    }
}

#[derive(Debug)]
pub struct Fixture {
    pub cpu: Box<Cpu>,
    pub host: VecHost,
    next_table: u64,
}

impl Default for Fixture {
    fn default() -> Self {
        Self::new()
    }
}

impl Fixture {
    #[must_use]
    pub fn new() -> Self {
        let mut cpu = boxed_cpu();
        cpu.head.phys_base = HOST_BASE;
        cpu.head.pgd = 0;
        cpu.front.generation = 1;
        cpu.flush_all();
        let size = usize::try_from((TABLE_FRAMES + DATA_FRAMES) * FRAME_BYTES).unwrap_or_default();
        Self { cpu, host: VecHost::new(HOST_BASE, size), next_table: 1 }
    }

    #[must_use]
    pub const fn frame_host(frame: u64) -> u64 {
        HOST_BASE + frame * FRAME_BYTES
    }

    #[must_use]
    pub const fn data_host(data_frame: u64) -> u64 {
        Self::frame_host(TABLE_FRAMES + data_frame)
    }

    #[must_use]
    pub const fn pointer_entry(frame: u64) -> u64 {
        (frame << pte::FRAME_SHIFT) | pte::VALID
    }

    #[must_use]
    pub const fn leaf_entry(data_frame: u64, flags: u64) -> u64 {
        ((TABLE_FRAMES + data_frame) << pte::FRAME_SHIFT) | flags
    }

    pub fn set_entry(&mut self, table_frame: u64, index: u64, entry: u64) {
        self.host.write::<u64>(Self::frame_host(table_frame) + index * ENTRY_BYTES, entry);
    }

    #[must_use]
    pub fn entry(&self, table_frame: u64, index: u64) -> u64 {
        self.host.read::<u64>(Self::frame_host(table_frame) + index * ENTRY_BYTES)
    }

    const fn index_at(va: u64, level: u32) -> u64 {
        (va >> (PAGE_SHIFT + INDEX_BITS * level)) & INDEX_MASK
    }

    fn table_for(&mut self, va: u64, level: u32) -> u64 {
        let mut table = 0;
        let mut at = LEVELS - 1;
        while at > level {
            let index = Self::index_at(va, at);
            let entry = self.entry(table, index);
            table = if entry & pte::VALID == 0 {
                let fresh = self.next_table;
                self.next_table += 1;
                self.set_entry(table, index, Self::pointer_entry(fresh));
                fresh
            } else {
                (entry >> pte::FRAME_SHIFT) & pte::FRAME_MASK
            };
            at -= 1;
        }
        table
    }

    pub fn map_entry(&mut self, va: u64, level: u32, entry: u64) {
        let table = self.table_for(va, level);
        self.set_entry(table, Self::index_at(va, level), entry);
    }

    pub fn map(&mut self, va: u64, data_frame: u64, flags: u64) {
        self.map_entry(va, 0, Self::leaf_entry(data_frame, flags));
    }

    pub fn mmu(&mut self) -> Mmu<'_, VecHost> {
        Mmu::of(&mut self.cpu, &mut self.host)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u64 = 0x8000_0000;
    const VALUE: u64 = 0x1122_3344_5566_7788;

    #[test]
    fn reads_back_what_it_wrote_at_every_width_without_alignment() {
        let mut host = VecHost::new(BASE, 32);
        host.write::<u64>(BASE + 3, VALUE);
        assert_eq!(host.read::<u64>(BASE + 3), VALUE);
        assert_eq!(host.read::<u32>(BASE + 3), 0x5566_7788);
        assert_eq!(host.read::<u16>(BASE + 3), 0x7788);
        assert_eq!(host.read::<u8>(BASE + 3), 0x88);
    }

    #[test]
    fn an_access_outside_the_memory_reads_zero_and_counts_a_fault_on_write() {
        let mut host = VecHost::new(BASE, 8);
        host.write::<u64>(BASE + 1, VALUE);
        assert_eq!(host.faults, 1);
        assert_eq!(host.read::<u32>(BASE - 1), 0);
        assert_eq!(host.read::<u64>(BASE + 8), 0);
        assert_eq!(host.read_irq(BASE), 0);
    }
}
