use thiserror::Error;

use crate::wire::Fault;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum Stop {
    #[error(transparent)]
    Malformed(#[from] Fault),
    #[error("a host import failed")]
    ImportFailed,
}

pub type Flow<T = ()> = Result<T, Stop>;
