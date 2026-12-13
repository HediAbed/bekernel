use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use egress_policy::Policy;
use serde::Deserialize;

use crate::bundle::{BundleError, bundled_boot};
use crate::console::{Console, Transcript, TranscriptSink};
use crate::display::DisplaySize;
use crate::exec::{ExecError, ExecRequest, exec};
use crate::exit::ExitReport;
use crate::kwsparse::{KwsparseError, create_image};
use crate::layers::{LayerError, layer_files};
use crate::log::Logger;
use crate::net::host_policy;
use crate::p9::{ConnectionLimit, Export, Tree, serve};
use crate::terminal::{printable, printable_text};
use crate::vm::{DiskSpec, RunningVm, VmConfig, VmError, VsockHandler, start};

const ROOT_USER: &str = "root";
const KWBOX: &str = "/usr/bin/kwbox";
const NINEP_PORT: u32 = 564;
const MAX_P9_CONNECTIONS: usize = 16;
const MOUNT_TIMEOUT: Duration = Duration::from_secs(120);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(120);
const COMMAND_TIMEOUT: Duration = Duration::from_mins(120);
const SYNC_TIMEOUT: Duration = Duration::from_mins(10);
const POWER_OFF_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const READ_ONLY_FLAG: &str = "ro";
const EXPORT_PREFIX: &str = "fs";
const STOP_CODE: i32 = 1;
const STOP_REASON: &str = "the build job stopped the machine";

#[derive(Debug, thiserror::Error)]
pub enum JobError {
    #[error("cannot read the job file {path}: {source}")]
    Read { path: PathBuf, source: io::Error },
    #[error("the job file is not valid: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("cannot read the kernel {path}: {source}")]
    Kernel { path: PathBuf, source: io::Error },
    #[error(transparent)]
    Bundle(#[from] BundleError),
    #[error(transparent)]
    Kwsparse(#[from] KwsparseError),
    #[error("cannot remove the old data disk {path}: {source}")]
    DataDisk { path: PathBuf, source: io::Error },
    #[error(transparent)]
    Layers(#[from] LayerError),
    #[error(transparent)]
    Vm(#[from] VmError),
    #[error(transparent)]
    Exec(#[from] ExecError),
    #[error("mount {path}: {detail}")]
    Mount { path: String, detail: String },
    #[error("cannot list the host network interfaces: {0}")]
    Interfaces(io::Error),
    #[error("power off failed: {0}")]
    PowerOff(String),
    #[error("{command}: exit {code}")]
    Command { command: String, code: String },
}

#[derive(Debug, Deserialize)]
pub struct MountSpec {
    pub guest: String,
    pub host: PathBuf,
    #[serde(rename = "readOnly")]
    pub read_only: bool,
}

#[derive(Debug, Deserialize)]
pub struct GuestCommand {
    pub file: String,
    pub args: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct DisplaySpec {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Deserialize)]
pub struct MachineSpec {
    #[serde(rename = "memoryMiB")]
    pub memory_mib: u32,
    #[serde(rename = "maxCpus")]
    pub max_cpus: u32,
    pub display: DisplaySpec,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VmJob {
    pub data_disk: PathBuf,
    pub data_disk_bytes: u64,
    pub layers: PathBuf,
    pub mounts: Vec<MountSpec>,
    pub machine: MachineSpec,
    pub commands: Vec<GuestCommand>,
    pub sync: String,
    pub power_off: String,
}

#[derive(Debug)]
pub struct JobRequest {
    pub job_file: PathBuf,
    pub kernel: PathBuf,
    pub smp_kernel: PathBuf,
}

#[derive(Debug, Clone, Copy)]
struct Clock {
    started: Instant,
}

impl Clock {
    fn step(&self, text: &str) {
        let seconds = self.started.elapsed().as_secs_f64().round();
        let _ = writeln!(io::stdout(), "[vm {seconds} s] {text}");
    }
}

pub fn read_job(path: &Path) -> Result<VmJob, JobError> {
    let text =
        fs::read_to_string(path).map_err(|source| JobError::Read { path: path.to_path_buf(), source })?;
    Ok(serde_json::from_str(&text)?)
}

fn create_fresh_data_disk(job: &VmJob, kernel: &Path) -> Result<(), JobError> {
    let bytes = fs::read(kernel).map_err(|source| JobError::Kernel { path: kernel.to_path_buf(), source })?;
    let template = bundled_boot(&bytes)?.data_disk_template()?;
    match fs::remove_file(&job.data_disk) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(source) => return Err(JobError::DataDisk { path: job.data_disk.clone(), source }),
    }
    Ok(create_image(&job.data_disk, template, job.data_disk_bytes)?)
}

fn exports_of(job: &VmJob) -> Result<Vec<Export>, JobError> {
    job.mounts
        .iter()
        .enumerate()
        .map(|(index, mount)| {
            let tree = Tree::open(&mount.host).map_err(|errno| JobError::Mount {
                path: mount.guest.clone(),
                detail: format!("cannot open {}: errno {}", mount.host.display(), errno.0),
            })?;
            Ok(Export { name: format!("{EXPORT_PREFIX}{index}"), tree, read_only: mount.read_only })
        })
        .collect()
}

fn p9_handler(exports: Arc<Vec<Export>>, log: Logger) -> VsockHandler {
    let limit = ConnectionLimit::new(MAX_P9_CONNECTIONS);
    Arc::new(move |stream| {
        let Some(admission) = limit.admit() else {
            log.line("[9p] too many connections, refusing one");
            return;
        };
        let (exports, log) = (exports.clone(), log.clone());
        thread::spawn(move || {
            serve(stream, exports, &log);
            drop(admission);
        });
    })
}

fn stream_to(mut sink: impl Write) -> impl FnMut(&[u8]) {
    move |bytes| {
        let _ = sink.write_all(&printable(bytes));
        let _ = sink.flush();
    }
}

fn root_request<'a>(file: &'a str, args: &'a [String], timeout: Duration) -> ExecRequest<'a> {
    ExecRequest { file, args, user: ROOT_USER, connect_timeout: CONNECT_TIMEOUT, session_timeout: timeout }
}

fn run_as_root(vm: &RunningVm, file: &str, args: &[String], timeout: Duration) -> Result<(), JobError> {
    let outcome = exec(
        &vm.remote(),
        &root_request(file, args, timeout),
        &mut stream_to(io::stdout()),
        &mut stream_to(io::stderr()),
    )?;
    match outcome.exit_code {
        Some(0) => Ok(()),
        code => Err(JobError::Command {
            command: format!("{file} {}", args.join(" ")),
            code: code.map_or_else(|| "signal".to_owned(), |code| code.to_string()),
        }),
    }
}

fn last_line(text: &str) -> String {
    text.trim().lines().next_back().unwrap_or_default().to_owned()
}

fn mount_one(vm: &RunningVm, export: &Export, mount: &MountSpec) -> Result<(), JobError> {
    let mut args = vec!["9p".to_owned(), export.name.clone(), mount.guest.clone()];
    if mount.read_only {
        args.push(READ_ONLY_FLAG.to_owned());
    }
    let request = ExecRequest { connect_timeout: MOUNT_TIMEOUT, ..root_request(KWBOX, &args, MOUNT_TIMEOUT) };
    let outcome = exec(&vm.remote(), &request, &mut |_| {}, &mut |_| {})?;
    if outcome.exit_code == Some(0) {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&outcome.stderr);
    let text = if stderr.trim().is_empty() { String::from_utf8_lossy(&outcome.stdout) } else { stderr };
    Err(JobError::Mount { path: mount.guest.clone(), detail: last_line(&printable_text(&text)) })
}

fn mount_all(vm: &RunningVm, job: &VmJob, exports: &[Export]) -> Result<(), JobError> {
    job.mounts.iter().zip(exports).try_for_each(|(mount, export)| mount_one(vm, export, mount))
}

fn egress_policy() -> Result<Policy, JobError> {
    host_policy().map_err(JobError::Interfaces)
}

fn machine_config(
    job: &VmJob,
    request: &JobRequest,
    transcript: &Transcript,
    exports: Arc<Vec<Export>>,
) -> Result<VmConfig, JobError> {
    let log_lines = transcript.clone();
    let log = Logger::new(move |line| {
        let _ = writeln!(io::stderr(), "{}", printable_text(line));
        log_lines.push_line(line);
    });
    let cpus =
        thread::available_parallelism().map_or(1, |count| u32::try_from(count.get()).unwrap_or(u32::MAX));
    Ok(VmConfig {
        kernel: request.kernel.clone(),
        smp_kernel: Some(request.smp_kernel.clone()),
        cpus: cpus.min(job.machine.max_cpus),
        memory_mib: job.machine.memory_mib,
        layers: layer_files(&job.layers)?,
        disks: vec![DiskSpec { path: job.data_disk.clone(), read_only: false }],
        console: Console::new(Box::new(TranscriptSink::new(transcript))),
        vsock_handlers: vec![(NINEP_PORT, p9_handler(exports, log.clone()))],
        log,
        display: Some(DisplaySize { width: job.machine.display.width, height: job.machine.display.height }),
        display_dpi: None,
        network: Some(egress_policy()?),
        sound: None,
    })
}

fn describe_exit(report: &ExitReport) -> String {
    let flush = report
        .flush_error
        .as_deref()
        .map_or_else(String::new, |error| format!(", flushing the disk failed: {error}"));
    format!("the machine ended with code {}: {}{flush}", report.code, report.reason)
}

fn shutdown_verdict(
    synced: &Result<(), JobError>,
    exit: Option<Result<ExitReport, VmError>>,
) -> Result<(), JobError> {
    if let Err(error) = synced {
        return Err(JobError::PowerOff(format!("sync failed: {error}")));
    }
    match exit {
        Some(Ok(report)) if report.halted_cleanly() => Ok(()),
        Some(Ok(report)) => Err(JobError::PowerOff(describe_exit(&report))),
        Some(Err(error)) => Err(JobError::PowerOff(error.to_string())),
        None => Err(JobError::PowerOff("the machine did not exit in time".to_owned())),
    }
}

fn request_power_off(vm: &RunningVm, job: &VmJob, clock: Clock) {
    let remote = vm.remote();
    let file = job.power_off.clone();
    thread::spawn(move || {
        let request = root_request(&file, &[], POWER_OFF_TIMEOUT);
        if let Err(error) = exec(&remote, &request, &mut |_| {}, &mut |_| {}) {
            clock.step(&format!("poweroff request ended: {error}"));
        }
    });
}

fn power_off(mut vm: RunningVm, job: &VmJob, clock: Clock) -> Result<(), JobError> {
    clock.step("powering off");
    let synced = run_as_root(&vm, &job.sync, &[], SYNC_TIMEOUT);
    let exit = if synced.is_ok() {
        request_power_off(&vm, job, clock);
        vm.wait_timeout(SHUTDOWN_TIMEOUT)
    } else {
        None
    };
    let verdict = shutdown_verdict(&synced, exit);
    if let Err(error) = &verdict {
        clock.step(&format!("clean power off failed, stopping the machine: {error}"));
        vm.stop(STOP_CODE, STOP_REASON);
        let _ = vm.wait_timeout(SHUTDOWN_TIMEOUT);
    }
    verdict
}

fn run_commands(vm: &RunningVm, job: &VmJob) -> Result<(), JobError> {
    job.commands.iter().try_for_each(|command| run_as_root(vm, &command.file, &command.args, COMMAND_TIMEOUT))
}

pub fn run_job(request: &JobRequest, transcript: &Transcript) -> Result<(), JobError> {
    let clock = Clock { started: Instant::now() };
    let job = read_job(&request.job_file)?;
    create_fresh_data_disk(&job, &request.kernel)?;
    clock.step("booting the build machine");
    let exports = Arc::new(exports_of(&job)?);
    let vm = start(machine_config(&job, request, transcript, exports.clone())?)?;
    let outcome = mount_all(&vm, &job, &exports).and_then(|()| run_commands(&vm, &job));
    let powered = power_off(vm, &job, clock);
    outcome.and(powered)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exit::ExitKind;
    use crate::jit::JitCounters;

    const JOB: &str = r#"{"dataDisk":"/w/data.img","dataDiskBytes":34359738368,"layers":"/w/layers",
        "mounts":[{"guest":"/mnt/a","host":"/h/a","readOnly":true},{"guest":"/mnt/b","host":"/h/b","readOnly":false}],
        "machine":{"memoryMiB":4096,"maxCpus":8,"display":{"width":1280,"height":800}},
        "commands":[{"file":"/bin/true","args":["x"]}],"sync":"/bin/sync","powerOff":"/sbin/poweroff"}"#;

    #[test]
    fn the_job_file_the_build_writes_parses_into_a_job() {
        let job: VmJob = serde_json::from_str(JOB).unwrap();
        assert_eq!(job.machine.memory_mib, 4096);
        assert_eq!(job.machine.display.width, 1280);
        assert_eq!(job.mounts.len(), 2);
        assert!(job.mounts[0].read_only);
        assert_eq!(job.commands[0].args, ["x"]);
    }

    #[test]
    fn each_mount_is_exported_under_its_position() {
        let mut job: VmJob = serde_json::from_str(JOB).unwrap();
        let directory = tempfile::tempdir().unwrap();
        job.mounts.iter_mut().for_each(|mount| mount.host = directory.path().to_path_buf());
        let names: Vec<(String, bool)> =
            exports_of(&job).unwrap().into_iter().map(|export| (export.name, export.read_only)).collect();
        assert_eq!(names, [("fs0".to_owned(), true), ("fs1".to_owned(), false)]);
    }

    #[test]
    fn a_mount_whose_host_directory_is_missing_fails_the_job_before_the_machine_boots() {
        let job: VmJob = serde_json::from_str(JOB).unwrap();
        assert!(matches!(exports_of(&job), Err(JobError::Mount { .. })));
    }

    fn report(code: i32, kind: ExitKind, flush_error: Option<&str>) -> ExitReport {
        ExitReport {
            code,
            kind,
            reason: "why".to_owned(),
            jit: JitCounters::default(),
            switches: 0,
            flush_error: flush_error.map(str::to_owned),
        }
    }

    #[test]
    fn a_clean_halt_after_a_good_sync_is_a_successful_power_off() {
        assert!(shutdown_verdict(&Ok(()), Some(Ok(report(0, ExitKind::Halt, None)))).is_ok());
    }

    #[test]
    fn a_failed_sync_a_timeout_a_bad_exit_or_a_failed_flush_fail_the_power_off() {
        let failed_sync = Err(JobError::Command { command: "sync".to_owned(), code: "1".to_owned() });
        assert!(shutdown_verdict(&failed_sync, None).is_err());
        assert!(shutdown_verdict(&Ok(()), None).is_err());
        assert!(shutdown_verdict(&Ok(()), Some(Ok(report(1, ExitKind::Halt, None)))).is_err());
        assert!(shutdown_verdict(&Ok(()), Some(Ok(report(0, ExitKind::Stopped, None)))).is_err());
        assert!(shutdown_verdict(&Ok(()), Some(Ok(report(0, ExitKind::Halt, Some("io"))))).is_err());
        assert!(shutdown_verdict(&Ok(()), Some(Err(VmError::EndedEarly))).is_err());
    }

    #[test]
    fn the_last_line_of_a_mount_failure_is_reported_without_control_bytes() {
        assert_eq!(last_line("first\nlast reason\n"), "last reason");
        assert_eq!(printable_text("a\x1b[31mb"), "a[31mb");
    }
}
