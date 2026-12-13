use std::env;
use std::path::PathBuf;

use super::failure::{Failure, Outcome, fail};

const KERNEL_VARIABLE: &str = "BEKERNEL_KERNEL";
const SMP_KERNEL_VARIABLE: &str = "BEKERNEL_SMP_KERNEL";
const LAYERS_VARIABLE: &str = "BEKERNEL_LAYERS";
const EROFS_TOOLS_VARIABLE: &str = "BEKERNEL_EROFS_TOOLS";
const XTASK_VARIABLE: &str = "BEKERNEL_XTASK";
const SCREENSHOTS_VARIABLE: &str = "BEKERNEL_SCREENSHOTS";

fn required(name: &str) -> Outcome<PathBuf> {
    match env::var_os(name) {
        Some(value) if !value.is_empty() => Ok(PathBuf::from(value)),
        _ => fail(format!("{name} must be set")),
    }
}

#[derive(Debug, Clone)]
pub struct Environment {
    pub kernel: PathBuf,
    pub smp_kernel: PathBuf,
    pub layers: PathBuf,
    pub screenshots: PathBuf,
}

impl Environment {
    pub fn read() -> Result<Self, Failure> {
        Ok(Self {
            kernel: required(KERNEL_VARIABLE)?,
            smp_kernel: required(SMP_KERNEL_VARIABLE)?,
            layers: required(LAYERS_VARIABLE)?,
            screenshots: required(SCREENSHOTS_VARIABLE)?,
        })
    }
}

pub fn erofs_tools() -> Outcome<PathBuf> {
    required(EROFS_TOOLS_VARIABLE)
}

pub fn xtask_binary() -> Outcome<PathBuf> {
    required(XTASK_VARIABLE)
}
