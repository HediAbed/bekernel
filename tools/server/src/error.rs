use std::io;

use thiserror::Error;

use crate::config::ConfigError;

#[derive(Debug, Error)]
pub enum ServerError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("cannot bind {address}: {source}")]
    Bind { address: String, source: io::Error },
    #[error("{address} is not a loopback address")]
    NotLoopback { address: String },
    #[error("cannot list the network interfaces: {0}")]
    Interfaces(io::Error),
    #[error("cannot find the directory of this program: {0}")]
    Program(io::Error),
    #[error("cannot install signal handlers: {0}")]
    Signal(io::Error),
    #[error("cannot print the address of the backend: {0}")]
    Announce(io::Error),
}
