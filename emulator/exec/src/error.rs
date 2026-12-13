use core::fmt;

use kwemu_state::Access;

use crate::route::Group;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryFault {
    pub address: u64,
    pub access: Access,
}

impl fmt::Display for MemoryFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?} access to {:#x} faults", self.access, self.address)
    }
}

impl core::error::Error for MemoryFault {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecError {
    Memory(MemoryFault),
    Unported(Group),
}

impl fmt::Display for ExecError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Memory(fault) => fault.fmt(formatter),
            Self::Unported(group) => write!(formatter, "the instruction group {group:?} is not supported"),
        }
    }
}

impl core::error::Error for ExecError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Memory(fault) => Some(fault),
            Self::Unported(_) => None,
        }
    }
}

impl From<MemoryFault> for ExecError {
    fn from(fault: MemoryFault) -> Self {
        Self::Memory(fault)
    }
}
