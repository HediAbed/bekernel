use kwemu_exec::Completion;
use kwemu_mmu::{Cpu, Host, LookupError};
use kwemu_state::Registers;

use crate::coherence::EpochCell;

pub const STORE_OK: u32 = 0;
pub const STORE_HIT_CODE: u32 = 1;
pub const STORE_FAULT: u32 = 2;
pub const STORE_LANES: usize = 4;

pub type StoreValues = [u64; STORE_LANES];

pub trait Guest: Host {
    fn epoch_cell(&self) -> &EpochCell;

    fn epoch_address(&self) -> u64 {
        self.epoch_cell().address()
    }

    fn load_slow(&mut self, cpu: &mut Cpu, va: u64, bytes: u64) -> u64;

    fn store_slow(&mut self, cpu: &mut Cpu, va: u64, bytes: u64, value: u64) -> u32;

    fn store_n_slow(&mut self, cpu: &mut Cpu, va: u64, stride: u64, values: StoreValues, count: u64) -> u32;

    fn retire_all(&mut self, cpu: &mut Cpu);

    fn exec(&mut self, cpu: &mut Cpu, regs: &mut Registers, word: u32) -> Completion;

    fn lookup_slow(&mut self, cpu: &mut Cpu, pc: u64) -> Result<usize, LookupError>;

    fn fetch(&mut self, cpu: &mut Cpu, va: u64) -> Option<u32>;
}
