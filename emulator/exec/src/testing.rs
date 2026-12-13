use kwemu_state::field::{BYTE_BITS, DOUBLE_WORD_BITS};
use kwemu_state::{A64Private, Access, Hart, Registers};

use crate::context::Context;
use crate::error::MemoryFault;
use crate::memory::{AtomicOperation, Memory, Size};

pub const PAGE_BYTES: u64 = 4096;
pub const MAX_PAGES: usize = 3;
const PAGE_LENGTH: usize = 4096;
const QUAD_BYTES: usize = 16;
const DOUBLE_BYTES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapError {
    TooManyPages,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatMemory {
    base: u64,
    pages: usize,
    writable: [bool; MAX_PAGES],
    bytes: [u8; MAX_PAGES * PAGE_LENGTH],
    pub stores: u64,
    pub last_invalidation: Option<u64>,
    pub last_probe: Option<(u64, Access)>,
}

impl FlatMemory {
    #[must_use]
    pub const fn new(base: u64) -> Self {
        Self {
            base,
            pages: 0,
            writable: [false; MAX_PAGES],
            bytes: [0; MAX_PAGES * PAGE_LENGTH],
            stores: 0,
            last_invalidation: None,
            last_probe: None,
        }
    }

    pub fn map(&mut self, pages: usize, writable: bool) -> Result<(), MapError> {
        if self.pages.wrapping_add(pages) > MAX_PAGES {
            return Err(MapError::TooManyPages);
        }
        let mut index = 0;
        while index < pages {
            self.writable[self.pages.wrapping_add(index)] = writable;
            index = index.wrapping_add(1);
        }
        self.pages = self.pages.wrapping_add(pages);
        Ok(())
    }

    fn offset_of(&self, address: u64, access: Access) -> Option<usize> {
        let offset = usize::try_from(address.wrapping_sub(self.base)).ok()?;
        let page = offset / PAGE_LENGTH;
        if page >= self.pages || (access == Access::Write && !self.writable[page]) {
            return None;
        }
        Some(offset)
    }

    fn span(&self, address: u64, length: u64, access: Access) -> Result<usize, MemoryFault> {
        let first = self.offset_of(address, access).ok_or(MemoryFault { address, access })?;
        let last_address = address.wrapping_add(length.wrapping_sub(1));
        self.offset_of(last_address, access).ok_or(MemoryFault { address: last_address, access })?;
        Ok(first)
    }

    #[must_use]
    pub fn bytes(&self, address: u64, length: usize) -> Option<&[u8]> {
        let offset = self.offset_of(address, Access::Read)?;
        self.bytes.get(offset..offset.checked_add(length)?)
    }

    pub fn write_bytes(&mut self, address: u64, bytes: &[u8]) {
        if let Some(offset) = self.offset_of(address, Access::Read)
            && let Some(target) = self.bytes.get_mut(offset..offset.wrapping_add(bytes.len()))
        {
            target.copy_from_slice(bytes);
        }
    }

    pub fn fill(&mut self, address: u64, value: u8, length: usize) {
        if let Some(offset) = self.offset_of(address, Access::Read)
            && let Some(target) = self.bytes.get_mut(offset..offset.wrapping_add(length))
        {
            target.fill(value);
        }
    }

    fn read(&self, offset: usize, length: usize) -> u128 {
        let mut buffer = [0_u8; QUAD_BYTES];
        buffer[..length].copy_from_slice(&self.bytes[offset..offset.wrapping_add(length)]);
        u128::from_le_bytes(buffer)
    }

    fn write(&mut self, offset: usize, length: usize, value: u128) {
        self.bytes[offset..offset.wrapping_add(length)].copy_from_slice(&value.to_le_bytes()[..length]);
    }
}

fn length_of(size: Size) -> usize {
    usize::try_from(size.bytes()).unwrap_or(QUAD_BYTES)
}

fn low_double(value: u128) -> u64 {
    let [first, second, third, fourth, fifth, sixth, seventh, eighth, ..] = value.to_le_bytes();
    u64::from_le_bytes([first, second, third, fourth, fifth, sixth, seventh, eighth])
}

fn width_mask(size: Size) -> u64 {
    if size == Size::Double { u64::MAX } else { 1_u64.wrapping_shl(bit_width(size)).wrapping_sub(1) }
}

fn bit_width(size: Size) -> u32 {
    u32::try_from(size.bytes()).unwrap_or(0).wrapping_mul(BYTE_BITS)
}

fn signed(value: u64, size: Size) -> i64 {
    let shift = DOUBLE_WORD_BITS.wrapping_sub(bit_width(size));
    value.wrapping_shl(shift).cast_signed().wrapping_shr(shift)
}

#[must_use]
pub fn apply(operation: AtomicOperation, size: Size, old: u64, operand: u64) -> u64 {
    let mask = width_mask(size);
    let (old, operand) = (old & mask, operand & mask);
    let result = match operation {
        AtomicOperation::Add => old.wrapping_add(operand),
        AtomicOperation::Clear => old & !operand,
        AtomicOperation::Xor => old ^ operand,
        AtomicOperation::Set => old | operand,
        AtomicOperation::SignedMax => {
            if signed(old, size) > signed(operand, size) {
                old
            } else {
                operand
            }
        }
        AtomicOperation::SignedMin => {
            if signed(old, size) < signed(operand, size) {
                old
            } else {
                operand
            }
        }
        AtomicOperation::UnsignedMax => old.max(operand),
        AtomicOperation::UnsignedMin => old.min(operand),
        AtomicOperation::Swap => operand,
    };
    result & mask
}

impl Memory for FlatMemory {
    fn load(&mut self, address: u64, size: Size) -> Result<u128, MemoryFault> {
        let offset = self.span(address, size.bytes(), Access::Read)?;
        Ok(self.read(offset, length_of(size)))
    }

    fn store(&mut self, address: u64, size: Size, value: u128) -> Result<(), MemoryFault> {
        let offset = self.span(address, size.bytes(), Access::Write)?;
        self.write(offset, length_of(size), value);
        self.stores = self.stores.wrapping_add(1);
        Ok(())
    }

    fn probe(&mut self, address: u64, access: Access) -> Result<(), MemoryFault> {
        self.last_probe = Some((address, access));
        self.offset_of(address, access).map(|_| ()).ok_or(MemoryFault { address, access })
    }

    fn invalidate_code(&mut self, address: u64) {
        self.last_invalidation = Some(address);
    }

    fn load_atomic(&mut self, address: u64, size: Size) -> Result<u64, MemoryFault> {
        let offset = self.span(address, size.bytes(), Access::Read)?;
        Ok(low_double(self.read(offset, length_of(size))))
    }

    fn store_atomic(&mut self, address: u64, size: Size, value: u64) -> Result<(), MemoryFault> {
        let offset = self.span(address, size.bytes(), Access::Write)?;
        self.write(offset, length_of(size), u128::from(value));
        self.stores = self.stores.wrapping_add(1);
        Ok(())
    }

    fn read_modify_write(
        &mut self,
        address: u64,
        size: Size,
        operation: AtomicOperation,
        operand: u64,
    ) -> Result<u64, MemoryFault> {
        let offset = self.span(address, size.bytes(), Access::Write)?;
        let old = low_double(self.read(offset, length_of(size)));
        self.write(offset, length_of(size), u128::from(apply(operation, size, old, operand)));
        Ok(old)
    }

    fn compare_exchange(
        &mut self,
        address: u64,
        size: Size,
        expected: u64,
        new: u64,
    ) -> Result<u64, MemoryFault> {
        let offset = self.span(address, size.bytes(), Access::Write)?;
        let old = low_double(self.read(offset, length_of(size)));
        let mask = width_mask(size);
        if old == expected & mask {
            self.write(offset, length_of(size), u128::from(new & mask));
        }
        Ok(old)
    }

    fn compare_exchange_pair(
        &mut self,
        address: u64,
        expected: (u64, u64),
        new: (u64, u64),
    ) -> Result<(u64, u64), MemoryFault> {
        let offset = self.span(address, Size::Quad.bytes(), Access::Write)?;
        let halves = self.read(offset, QUAD_BYTES).to_le_bytes();
        let mut low = [0_u8; DOUBLE_BYTES];
        let mut high = [0_u8; DOUBLE_BYTES];
        low.copy_from_slice(&halves[..DOUBLE_BYTES]);
        high.copy_from_slice(&halves[DOUBLE_BYTES..QUAD_BYTES]);
        let old = (u64::from_le_bytes(low), u64::from_le_bytes(high));
        if old == expected {
            self.write(offset, DOUBLE_BYTES, u128::from(new.0));
            self.write(offset.wrapping_add(DOUBLE_BYTES), DOUBLE_BYTES, u128::from(new.1));
        }
        Ok(old)
    }
}

#[derive(Debug)]
pub struct Machine {
    pub regs: Registers,
    pub hart: Hart,
    pub private: A64Private,
    pub memory: FlatMemory,
}

impl Machine {
    #[must_use]
    pub fn new(window_base: u64) -> Self {
        let mut private = A64Private::ZERO;
        private.isa = ALL_FEATURES;
        Self { regs: Registers::ZERO, hart: Hart::new(), private, memory: FlatMemory::new(window_base) }
    }

    pub fn context(&mut self) -> Context<'_, FlatMemory> {
        Context {
            regs: &mut self.regs,
            hart: &mut self.hart,
            private: &mut self.private,
            memory: &mut self.memory,
        }
    }

    #[must_use]
    pub fn vector(&self, number: usize) -> u128 {
        u128::from(self.regs.v[number])
    }

    pub fn set_vector(&mut self, number: usize, value: u128) {
        self.regs.v[number] = kwemu_state::Vector::from(value);
    }

    pub fn run(&mut self, word: u32) -> Result<kwemu_state::Exit, crate::ExecError> {
        crate::exec(&mut self.context(), word)
    }
}

pub const ALL_FEATURES: u64 = kwemu_state::isa::IMPLEMENTED;
