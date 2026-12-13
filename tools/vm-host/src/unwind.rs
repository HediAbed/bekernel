use crate::events::StopRequest;

#[derive(Debug, thiserror::Error)]
pub enum Unwind {
    #[error("the kernel stack was dropped")]
    StackDropped,
    #[error("the kernel exited with code {0}")]
    Exit(i32),
    #[error("stopped by the host: {}", .0.reason)]
    Stopped(StopRequest),
    #[error("{0}")]
    Fatal(String),
    #[error("wasm trap: {0}")]
    Trap(String),
}

impl Unwind {
    #[must_use]
    pub fn into_error(self) -> wasmtime::Error {
        wasmtime::Error::new(self)
    }
}
