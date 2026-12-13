use kwemu_state::{A64Private, Access, Exit, Hart, Isa, Registers, TrapKind};

use crate::error::MemoryFault;
use crate::memory::{Memory, Size};

pub const PAGE_SHIFT: u32 = 12;

#[derive(Debug)]
pub struct Context<'a, M: Memory> {
    pub regs: &'a mut Registers,
    pub hart: &'a mut Hart,
    pub private: &'a mut A64Private,
    pub memory: &'a mut M,
}

impl<M: Memory> Context<'_, M> {
    #[must_use]
    pub const fn isa(&self) -> Isa {
        self.private.isa()
    }

    pub const fn illegal(&mut self, word: u32) -> Exit {
        self.hart.raise(TrapKind::Illegal, word as u64);
        Exit::Trap
    }

    pub const fn misaligned(&mut self, address: u64) -> Exit {
        self.hart.raise(TrapKind::Misaligned, address);
        Exit::Trap
    }

    pub const fn syscall(&mut self) -> Exit {
        self.hart.raise_without_value(TrapKind::Syscall);
        Exit::Trap
    }

    pub const fn breakpoint(&mut self, word: u32) -> Exit {
        self.hart.raise(TrapKind::Breakpoint, word as u64);
        Exit::Trap
    }

    pub const fn jump(&mut self, target: u64) -> Exit {
        self.regs.pc = target;
        Exit::Jump
    }

    pub fn load(&mut self, address: u64, size: Size) -> Result<u128, MemoryFault> {
        self.memory.load(address, size)
    }

    pub fn store(&mut self, address: u64, size: Size, value: u128) -> Result<(), MemoryFault> {
        self.memory.store(address, size, value)
    }

    pub fn probe_write(&mut self, address: u64, length: u64) -> Result<(), MemoryFault> {
        self.memory.probe(address, Access::Write)?;
        let last = address.wrapping_add(length.wrapping_sub(1));
        if last.wrapping_shr(PAGE_SHIFT) != address.wrapping_shr(PAGE_SHIFT) {
            self.memory.probe(last, Access::Write)?;
        }
        Ok(())
    }

    pub fn barrier(&self) {
        self.hart.full_barrier();
    }
}
