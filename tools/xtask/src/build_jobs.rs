use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::XtaskError;
use crate::desktop_layout::BuildMachine;
use crate::process;
use crate::workspace::Workspace;

const VM_JOB: &str = "vm";
const JOB_DIRECTORY: &str = "jobs";
const REQUEST_SUFFIX: &str = "request.json";
const VM_JOB_DEADLINE: Duration = Duration::from_mins(120);

#[derive(Debug, Serialize, Deserialize)]
pub struct GuestCommand {
    pub file: String,
    pub args: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct VmMount {
    pub guest: String,
    pub host: PathBuf,
    #[serde(rename = "readOnly")]
    pub read_only: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VmJob {
    pub data_disk: PathBuf,
    pub data_disk_bytes: u64,
    pub layers: PathBuf,
    pub mounts: Vec<VmMount>,
    pub machine: BuildMachine,
    pub commands: Vec<GuestCommand>,
    pub sync: String,
    pub power_off: String,
}

pub fn run_vm_job(workspace: &Workspace, job: &VmJob) -> Result<String, XtaskError> {
    let directory = workspace.image_work_directory().join(JOB_DIRECTORY);
    fs::create_dir_all(&directory).map_err(XtaskError::io(&directory))?;
    let file = directory.join(format!("{VM_JOB}.{REQUEST_SUFFIX}"));
    let message = |source| XtaskError::JobMessage { job: VM_JOB.to_owned(), source };
    fs::write(&file, serde_json::to_vec(job).map_err(message)?).map_err(XtaskError::io(&file))?;
    process::run_vm_job(workspace, &file, VM_JOB_DEADLINE)
}
