use kwemu_mmu::walk::pte;

use crate::layout::PAGE_BYTES;

pub const PAGE_SHIFT: u32 = 12;
pub const PAGE_SIZE: u64 = PAGE_BYTES as u64;
pub const CODE_BASE: u64 = 0x40_0000;
pub const CODE_PAGES: usize = 3;
pub const DATA_BASE: u64 = 0x1000_8000;
pub const DATA_PAGES: usize = 8;
pub const IRQ_VA: u64 = 0x2000_4000;
pub const CODE_BYTES: usize = CODE_PAGES * PAGE_BYTES;
pub const DATA_BYTES: usize = DATA_PAGES * PAGE_BYTES;
pub const CANONICAL_LIMIT: u64 = 1 << 48;

const TABLE_FRAMES: usize = 16;
const CODE_FIRST_FRAME: usize = TABLE_FRAMES;
const DATA_FIRST_FRAME: usize = CODE_FIRST_FRAME + CODE_PAGES;
const IRQ_FRAME: usize = DATA_FIRST_FRAME + DATA_PAGES;
const LEVELS: u32 = 4;
const INDEX_BITS: u32 = 9;
const INDEX_MASK: u64 = (1 << INDEX_BITS) - 1;
const ENTRY_BYTES: usize = 8;
const ALWAYS: u64 = pte::VALID | pte::READABLE | pte::USER | pte::ACCESSED;
const WRITE: u64 = pte::WRITABLE | pte::DIRTY;

pub const IRQ_OFFSET: usize = IRQ_FRAME * PAGE_BYTES;
pub const CODE_OFFSET: usize = CODE_FIRST_FRAME * PAGE_BYTES;
pub const DATA_OFFSET: usize = DATA_FIRST_FRAME * PAGE_BYTES;
pub const GUEST_OFFSET: usize = CODE_OFFSET;
pub const GUEST_BYTES: usize = IRQ_OFFSET + PAGE_BYTES - CODE_OFFSET;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageKind {
    ReadWrite,
    ReadOnly,
    Unmapped,
    CodeAlias,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddressSpace {
    pub data: [PageKind; DATA_PAGES],
    pub writable_code: bool,
}

#[must_use]
pub const fn data_page(index: usize) -> u64 {
    DATA_BASE + index as u64 * PAGE_SIZE
}

struct Tables<'a> {
    ram: &'a mut [u8],
    next: usize,
}

impl Tables<'_> {
    fn read(&self, frame: usize, index: u64) -> u64 {
        let at = frame * PAGE_BYTES + usize::try_from(index).unwrap_or_default() * ENTRY_BYTES;
        let mut bytes = [0; ENTRY_BYTES];
        bytes.copy_from_slice(&self.ram[at..at + ENTRY_BYTES]);
        u64::from_le_bytes(bytes)
    }

    fn write(&mut self, frame: usize, index: u64, entry: u64) {
        let at = frame * PAGE_BYTES + usize::try_from(index).unwrap_or_default() * ENTRY_BYTES;
        self.ram[at..at + ENTRY_BYTES].copy_from_slice(&entry.to_le_bytes());
    }

    fn descend(&mut self, table: usize, index: u64) -> usize {
        let entry = self.read(table, index);
        if entry & pte::VALID != 0 {
            return usize::try_from((entry >> pte::FRAME_SHIFT) & pte::FRAME_MASK).unwrap_or_default();
        }
        let fresh = self.next;
        self.next += 1;
        self.write(table, index, ((fresh as u64) << pte::FRAME_SHIFT) | pte::VALID);
        fresh
    }

    fn map(&mut self, va: u64, frame: usize, flags: u64) {
        let mut table = 0;
        for level in (1..LEVELS).rev() {
            let index = (va >> (PAGE_SHIFT + INDEX_BITS * level)) & INDEX_MASK;
            table = self.descend(table, index);
        }
        let leaf = (va >> PAGE_SHIFT) & INDEX_MASK;
        self.write(table, leaf, ((frame as u64) << pte::FRAME_SHIFT) | flags);
    }
}

fn data_flags(kind: PageKind) -> Option<(usize, u64)> {
    match kind {
        PageKind::ReadWrite => Some((0, ALWAYS | WRITE)),
        PageKind::ReadOnly => Some((0, ALWAYS)),
        PageKind::CodeAlias => Some((CODE_FIRST_FRAME, ALWAYS | WRITE)),
        PageKind::Unmapped => None,
    }
}

pub fn install_tables(ram: &mut [u8], space: &AddressSpace) {
    let mut tables = Tables { ram, next: 1 };
    let code_flags = ALWAYS | pte::EXECUTABLE | if space.writable_code { WRITE } else { 0 };
    for page in 0..CODE_PAGES {
        tables.map(CODE_BASE + page as u64 * PAGE_SIZE, CODE_FIRST_FRAME + page, code_flags);
    }
    for (page, kind) in space.data.iter().enumerate() {
        if let Some((frame, flags)) = data_flags(*kind) {
            let frame = if frame == 0 { DATA_FIRST_FRAME + page } else { frame };
            tables.map(data_page(page), frame, flags);
        }
    }
    tables.map(IRQ_VA, IRQ_FRAME, ALWAYS | WRITE);
}

const _: () = assert!(IRQ_FRAME < crate::layout::RAM_BYTES / PAGE_BYTES);
