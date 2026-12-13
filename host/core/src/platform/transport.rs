use crate::handle::Handle;
use crate::task::{Completion, Stream};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheMode {
    Default,
    ForceCache,
    Reload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteRange {
    pub start: u64,
    pub last: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub response: Handle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Body {
    pub received: usize,
    pub finished: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct TransportError(pub String);

pub trait Transport {
    fn fetch(
        &self,
        url: &str,
        range: ByteRange,
        cache: CacheMode,
    ) -> Completion<Result<Reply, TransportError>>;
    fn header(&self, response: Handle, name: &str) -> Option<String>;
    fn stream(
        &self,
        response: Handle,
        buffer: Handle,
        capacity: usize,
    ) -> Stream<Result<Body, TransportError>>;
    fn cancel(&self, response: Handle);
    fn allocate(&self, length: usize) -> Handle;
    fn release(&self, handle: Handle);
    fn copy_to_guest(&self, source: Handle, offset: usize, address: u64, length: usize);
    fn copy_to_memory(&self, source: Handle, offset: usize, target: &mut [u8]);
}
