#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConnectionKey {
    pub local_port: u32,
    pub remote_port: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chunk {
    Data(Vec<u8>),
    Eof,
    Reset,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VsockError {
    #[error("the desktop refused the connection to port {0}")]
    Refused(u32),
    #[error("the desktop did not respond in time")]
    TimedOut,
    #[error("the connection was reset")]
    Reset,
    #[error("the desktop has stopped")]
    Gone,
}

pub trait Peer {
    fn chunk(&mut self, chunk: Chunk);
    fn release(&mut self, bytes: usize);
    fn close_window(&mut self);
    fn answer(&mut self, outcome: Result<ConnectionKey, VsockError>) -> bool;
}
