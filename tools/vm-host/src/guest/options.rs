use std::path::PathBuf;
use std::time::Duration;

use crate::display::DisplaySize;
use crate::events::MachineGone;
use crate::exec::ExecError;
use crate::layers::LayerError;
use crate::log::Logger;
use crate::sound::SoundWriter;
use crate::vm::{DiskSpec, VmError};

const DEFAULT_EXEC_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, thiserror::Error)]
pub enum GuestError {
    #[error(transparent)]
    Vm(#[from] VmError),
    #[error(transparent)]
    Layers(#[from] LayerError),
    #[error(transparent)]
    Exec(#[from] ExecError),
    #[error(transparent)]
    Gone(#[from] MachineGone),
    #[error("cannot list the host network interfaces: {0}")]
    Interfaces(std::io::Error),
    #[error("the machine did not answer in time")]
    NoAnswer,
}

#[derive(Debug, Clone, Copy)]
pub struct GuestDisplay {
    pub size: DisplaySize,
    pub dpi: Option<f64>,
}

#[derive(Debug)]
pub struct GuestOptions {
    pub kernel: PathBuf,
    pub smp_kernel: PathBuf,
    pub layers: PathBuf,
    pub disks: Vec<DiskSpec>,
    pub cpus: u32,
    pub memory_mib: u32,
    pub display: Option<GuestDisplay>,
    pub sound: Option<SoundWriter>,
    pub network: bool,
    pub log: Logger,
}

#[derive(Debug, Clone)]
pub struct ExecOptions {
    pub user: String,
    pub timeout: Duration,
}

impl Default for ExecOptions {
    fn default() -> Self {
        Self { user: String::new(), timeout: DEFAULT_EXEC_TIMEOUT }
    }
}

impl ExecOptions {
    #[must_use]
    pub fn as_user(user: &str) -> Self {
        Self { user: user.to_owned(), ..Self::default() }
    }

    #[must_use]
    pub fn within(self, timeout: Duration) -> Self {
        Self { timeout, ..self }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
}
