use crate::handle::Handle;
use crate::task::Completion;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileErrorKind {
    NotFound,
    InUse,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct FileError {
    pub kind: FileErrorKind,
    pub name: String,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    Available,
    NoStorage,
    InsecureContext,
    NotDedicatedWorker,
}

pub trait Files {
    fn support(&self) -> Support;
    fn root(&self) -> Completion<Result<Handle, FileError>>;
    fn child(&self, directory: Handle, name: &str) -> Completion<Result<Handle, FileError>>;
    fn list(&self, directory: Handle) -> Completion<Result<Vec<String>, FileError>>;
    fn open(&self, directory: Handle, name: &str, create: bool) -> Completion<Result<Handle, FileError>>;
    fn remove(&self, directory: Handle, name: &str) -> Completion<Result<(), FileError>>;
    fn read(&self, file: Handle, at: u64, target: &mut [u8]) -> Result<usize, FileError>;
    fn write(&self, file: Handle, at: u64, bytes: &[u8]) -> Result<usize, FileError>;
    fn read_guest(&self, file: Handle, at: u64, address: u64, length: usize) -> Result<usize, FileError>;
    fn write_guest(&self, file: Handle, at: u64, address: u64, length: usize) -> Result<usize, FileError>;
    fn length(&self, file: Handle) -> Result<u64, FileError>;
    fn flush(&self, file: Handle) -> Result<(), FileError>;
    fn close(&self, file: Handle) -> Result<(), FileError>;
}
