use kwemu_mmu::Cpu;
use kwemu_state::Registers;

use crate::guest::Guest;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Next {
    Cont = 0,
    Done = 1,
    Fault = 2,
    Trap = 3,
    Stop = 4,
    Counter = 5,
    Side = 6,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub next: Next,
    pub k: u64,
    pub left: u64,
}

pub const OUTCOME_WORDS: usize = 3;
pub const OUTCOME_NEXT: usize = 0;
pub const OUTCOME_K: usize = 1;
pub const OUTCOME_LEFT: usize = 2;

pub const PACKED_K_SHIFT: u32 = 8;

pub type OutcomeWords = [u64; OUTCOME_WORDS];

impl Outcome {
    #[must_use]
    pub const fn packed(self) -> u64 {
        self.next as u64 | self.k << PACKED_K_SHIFT
    }
}

#[derive(Debug)]
pub struct Cx<'a, G: Guest> {
    pub regs: &'a mut Registers,
    pub cpu: &'a mut Cpu,
    pub guest: &'a mut G,
    pub end_pc: u64,
}
