#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum Errno {
    Success = 0,
    WouldBlock = 6,
    BadDescriptor = 8,
    Fault = 21,
    InvalidArgument = 28,
    Io = 29,
    TooManyOpenFiles = 33,
    NameTooLong = 37,
    NoEntry = 44,
    NoMemory = 48,
    NotDirectory = 54,
    ReadOnly = 69,
}

impl From<Errno> for u32 {
    fn from(errno: Errno) -> Self {
        Self::from(errno as u16)
    }
}
