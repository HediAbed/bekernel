use kwemu_mmu::Cpu;

use crate::dispatch::Generics;

pub const COMPILE_WARM: u32 = 1;
pub const COMPILE_REGISTER: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Emitted {
    Module(usize),
    Unsupported,
    Overflow,
}

pub trait Platform {
    fn caps(&mut self) -> u32;

    fn compile(&mut self, cpu: &mut Cpu, length: usize, slot: u32, flags: u32) -> bool;

    fn free(&mut self, slot: u32);

    fn table_slot(&self, entry: usize) -> u32;

    fn generics(&self, caps: u32) -> Generics;

    fn emit(&mut self, cpu: &mut Cpu, members: &[u32], limit: &mut usize) -> Emitted;

    fn read_irq(&self, address: u64) -> u32;

    fn register(&mut self, _cpu: &mut Cpu) {}
}
