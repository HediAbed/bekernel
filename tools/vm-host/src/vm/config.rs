use std::path::PathBuf;
use std::sync::Arc;

use crate::console::Console;
use egress_policy::Policy;

use crate::display::DisplaySize;
use crate::log::Logger;
use crate::sound::SoundWriter;
use crate::vsock::VsockStream;

pub type VsockHandler = Arc<dyn Fn(VsockStream) + Send + Sync>;

#[derive(Debug, Clone)]
pub struct DiskSpec {
    pub path: PathBuf,
    pub read_only: bool,
}

pub struct VmConfig {
    pub kernel: PathBuf,
    pub smp_kernel: Option<PathBuf>,
    pub cpus: u32,
    pub memory_mib: u32,
    pub layers: Vec<PathBuf>,
    pub disks: Vec<DiskSpec>,
    pub console: Console,
    pub log: Logger,
    pub vsock_handlers: Vec<(u32, VsockHandler)>,
    pub display: Option<DisplaySize>,
    pub display_dpi: Option<f64>,
    pub network: Option<Policy>,
    pub sound: Option<SoundWriter>,
}

impl std::fmt::Debug for VmConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("VmConfig")
            .field("kernel", &self.kernel)
            .field("cpus", &self.cpus)
            .finish_non_exhaustive()
    }
}
