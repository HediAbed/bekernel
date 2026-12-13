use kwemu_state::layout::values;

use crate::host::Host;
use crate::types::{Block, Cpu};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookupError {
    Misaligned,
    PageFault,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Release {
    Ring,
    Other,
}

impl Release {
    #[must_use]
    pub const fn code(self) -> u64 {
        match self {
            Self::Ring => values::DROP_RING as u64,
            Self::Other => values::DROP_OTHER as u64,
        }
    }
}

pub trait BlockHooks<H: Host> {
    const MAX_SLOTS: usize;

    fn check(pc: u64) -> bool;

    fn validate(host: &H, cpu: &Cpu, block: &Block) -> bool;

    fn decode(host: &H, cpu: &mut Cpu, pc: u64, host_address: u64) -> Block;
}

pub trait CompiledCode {
    fn drop_member(&mut self, cpu: &mut Cpu, block: usize, reason: Release);

    fn release_all(&mut self, cpu: &mut Cpu);
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NoJit;

impl CompiledCode for NoJit {
    fn drop_member(&mut self, _cpu: &mut Cpu, _block: usize, _reason: Release) {}

    fn release_all(&mut self, _cpu: &mut Cpu) {}
}
