use device_kit::GuestFault;

use crate::errno::Errno;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum WasiError {
    #[error("the descriptor is not open or has the wrong type")]
    BadDescriptor,
    #[error("the descriptor is not a directory")]
    NotDirectory,
    #[error("no console input is queued")]
    WouldBlock,
    #[error("the arguments of the call are invalid")]
    InvalidArgument,
    #[error("the device does not have enough memory for the request")]
    NoMemory,
    #[error("no such file")]
    NoEntry,
    #[error("the file system is read only")]
    ReadOnly,
    #[error("the path is too long")]
    NameTooLong,
    #[error("too many files are open")]
    TooManyOpenFiles,
    #[error("a host import failed during the call")]
    ImportFailed,
    #[error(transparent)]
    Guest(#[from] GuestFault),
}

impl WasiError {
    #[must_use]
    pub fn errno(&self) -> Errno {
        match self {
            Self::BadDescriptor => Errno::BadDescriptor,
            Self::NotDirectory => Errno::NotDirectory,
            Self::WouldBlock => Errno::WouldBlock,
            Self::InvalidArgument => Errno::InvalidArgument,
            Self::NoMemory => Errno::NoMemory,
            Self::NoEntry => Errno::NoEntry,
            Self::ReadOnly => Errno::ReadOnly,
            Self::NameTooLong => Errno::NameTooLong,
            Self::TooManyOpenFiles => Errno::TooManyOpenFiles,
            Self::ImportFailed => Errno::Io,
            Self::Guest(_) => Errno::Fault,
        }
    }
}

#[must_use]
pub fn status(result: Result<(), WasiError>) -> u32 {
    result.map_or_else(|error| u32::from(error.errno()), |()| u32::from(Errno::Success))
}
