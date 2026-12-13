use super::fields::RT;
use crate::word::Word;

const MOVE_FROM_SYSTEM: u32 = 0xd530_0000;
const MOVE_TO_SYSTEM: u32 = 0xd510_0000;
const INSTRUCTION_CACHE_INVALIDATE: u32 = 0xd50b_7520;
const DATA_CACHE_CLEAN: u32 = 0xd50b_7b20;
const SELECT_NZCV: u32 = 0x000b_4200;
const SELECT_FPCR: u32 = 0x000b_4400;
const SELECT_FPSR: u32 = 0x000b_4420;
const SELECT_THREAD_POINTER: u32 = 0x000b_d040;
const SELECT_VIRTUAL_COUNTER: u32 = 0x000b_e040;
const DATA_CACHE_ZERO: u32 = 0xd50b_7420;

pub const NOP: u32 = 0xd503_201f;
pub const DATA_MEMORY_BARRIER: u32 = 0xd503_3bbf;
pub const DATA_SYNC_BARRIER: u32 = 0xd503_3b9f;
pub const INSTRUCTION_BARRIER: u32 = 0xd503_3fdf;
pub const FULL_MEMORY_BARRIER: u32 = 0xd503_3fbf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemRegister {
    Nzcv,
    Fpcr,
    Fpsr,
    ThreadPointer,
    VirtualCounter,
}

impl SystemRegister {
    const fn select(self) -> u32 {
        match self {
            Self::Nzcv => SELECT_NZCV,
            Self::Fpcr => SELECT_FPCR,
            Self::Fpsr => SELECT_FPSR,
            Self::ThreadPointer => SELECT_THREAD_POINTER,
            Self::VirtualCounter => SELECT_VIRTUAL_COUNTER,
        }
    }
}

#[must_use]
pub fn read_system(register: SystemRegister, rt: u32) -> u32 {
    Word::new(MOVE_FROM_SYSTEM | register.select()).with(RT, rt).bits()
}

#[must_use]
pub fn write_system(register: SystemRegister, rt: u32) -> u32 {
    Word::new(MOVE_TO_SYSTEM | register.select()).with(RT, rt).bits()
}

#[must_use]
pub fn instruction_cache_invalidate(rt: u32) -> u32 {
    Word::new(INSTRUCTION_CACHE_INVALIDATE).with(RT, rt).bits()
}

#[must_use]
pub fn data_cache_clean(rt: u32) -> u32 {
    Word::new(DATA_CACHE_CLEAN).with(RT, rt).bits()
}

#[must_use]
pub fn data_cache_zero(rt: u32) -> u32 {
    Word::new(DATA_CACHE_ZERO).with(RT, rt).bits()
}
