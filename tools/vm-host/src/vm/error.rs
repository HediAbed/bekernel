use std::path::PathBuf;

use crate::abi::MemoryCanGrow;
use crate::bundle::BundleError;
use crate::disk::DiskError;
use crate::wasi_device::WasiSetupError;

#[derive(Debug, thiserror::Error)]
pub enum VmError {
    #[error("cannot read the kernel {path}: {source}")]
    Kernel { path: PathBuf, source: std::io::Error },
    #[error(transparent)]
    Bundle(#[from] BundleError),
    #[error(transparent)]
    Disk(#[from] DiskError),
    #[error(transparent)]
    Memory(#[from] MemoryCanGrow),
    #[error(transparent)]
    Wasi(#[from] WasiSetupError),
    #[error("the kernel module is not usable: {0}")]
    Wasm(String),
    #[error("{0} CPUs asked, but the kernel was built for one: derive the SMP kernel first")]
    NoSmpKernel(u32),
    #[error("the machine thread could not be started: {0}")]
    Thread(std::io::Error),
    #[error("the machine ended before it started")]
    EndedEarly,
    #[error("the machine failed: {0}")]
    Failed(String),
}

impl From<wasmtime::Error> for VmError {
    fn from(error: wasmtime::Error) -> Self {
        Self::Wasm(format!("{error:#}"))
    }
}
