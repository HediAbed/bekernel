mod codec;
mod from_worker;
mod to_worker;

pub use codec::{DecodeError, Decoder, Encoder};
pub use from_worker::{BootStage, DiskFailure, ExitInfo, FromWorker, Progress};
pub use to_worker::{BootSpec, DiskSpec, KernelSource, SizeRequest, ToWorker};

use crate::Handle;

pub const MAX_OBJECTS: usize = 4;
pub const NO_OBJECT: Handle = Handle::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub bytes: bool,
    pub objects: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wire {
    pub kind: u32,
    pub bytes: Vec<u8>,
    pub objects: [Handle; MAX_OBJECTS],
    pub transfer: u32,
}

impl Wire {
    #[must_use]
    pub fn plain(kind: u32, bytes: Vec<u8>) -> Self {
        Self { kind, bytes, objects: [NO_OBJECT; MAX_OBJECTS], transfer: 0 }
    }

    pub fn object(&self, index: usize) -> Result<Handle, DecodeError> {
        Some(self.objects[index]).filter(|handle| *handle != NO_OBJECT).ok_or(DecodeError::Object(index))
    }
}

#[cfg(test)]
mod tests;
