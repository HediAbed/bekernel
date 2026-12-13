use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::console::{Console, Transcript, TranscriptSink};
use crate::exec::{DEFAULT_CONNECT_TIMEOUT, ExecError, ExecRequest, exec};
use crate::layers::{LayerError, layer_files};
use crate::log::Logger;
use crate::vm::{VmConfig, VmError, start};

const BOOT_CPUS: u32 = 2;
const BOOT_MEMORY_MIB: u32 = 2048;
const FILE_PRINTER: &str = "/bin/cat";
const BASE_STATE_FILE: &str = "/run/kw-base";
const LAYERS_PREFIX: &str = "layers=";
const LAYER_SEPARATOR: char = ' ';
const ROOT_USER: &str = "root";
const SESSION_TIMEOUT: Duration = Duration::from_secs(120);
const STOP_GRACE: Duration = Duration::from_secs(12);
const STOP_CODE: i32 = 0;
const STOP_REASON: &str = "the boot check is done";

#[derive(Debug, thiserror::Error)]
pub enum BootCheckError {
    #[error(transparent)]
    Layers(#[from] LayerError),
    #[error(transparent)]
    Vm(#[from] VmError),
    #[error(transparent)]
    Exec(#[from] ExecError),
    #[error("the guest did not report its layers: {0}")]
    NoLayers(String),
}

#[derive(Debug, Serialize)]
pub struct BootReport {
    pub layers: Vec<String>,
    #[serde(rename = "bootMs")]
    pub boot_ms: u128,
}

#[derive(Debug)]
pub struct BootCheckRequest {
    pub kernel: PathBuf,
    pub smp_kernel: PathBuf,
    pub layers: PathBuf,
}

fn reported_layers(
    output: &str,
    exit_code: Option<i32>,
    stderr: &str,
) -> Result<Vec<String>, BootCheckError> {
    let line = output.lines().find_map(|line| line.strip_prefix(LAYERS_PREFIX)).map(str::trim);
    match (exit_code, line) {
        (Some(0), Some(layers)) if !layers.is_empty() => {
            Ok(layers.split(LAYER_SEPARATOR).map(str::to_owned).collect())
        }
        _ => Err(BootCheckError::NoLayers(stderr.trim().to_owned())),
    }
}

fn config_for(request: &BootCheckRequest, transcript: &Transcript) -> Result<VmConfig, BootCheckError> {
    let log_lines = transcript.clone();
    Ok(VmConfig {
        kernel: request.kernel.clone(),
        smp_kernel: Some(request.smp_kernel.clone()),
        cpus: BOOT_CPUS,
        memory_mib: BOOT_MEMORY_MIB,
        layers: layer_files(&request.layers)?,
        disks: Vec::new(),
        console: Console::new(Box::new(TranscriptSink::new(transcript))),
        log: Logger::new(move |line| log_lines.push_line(line)),
        vsock_handlers: Vec::new(),
        display: None,
        display_dpi: None,
        network: None,
        sound: None,
    })
}

pub fn boot_check(request: &BootCheckRequest, transcript: &Transcript) -> Result<BootReport, BootCheckError> {
    let started = Instant::now();
    let mut vm = start(config_for(request, transcript)?)?;
    let outcome = exec(
        &vm.remote(),
        &ExecRequest {
            file: FILE_PRINTER,
            args: &[BASE_STATE_FILE.to_owned()],
            user: ROOT_USER,
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            session_timeout: SESSION_TIMEOUT,
        },
        &mut |_| {},
        &mut |_| {},
    );
    let boot_ms = started.elapsed().as_millis();
    vm.stop(STOP_CODE, STOP_REASON);
    let _ = vm.wait_timeout(STOP_GRACE);
    let outcome = outcome?;
    let layers = reported_layers(
        &String::from_utf8_lossy(&outcome.stdout),
        outcome.exit_code,
        &String::from_utf8_lossy(&outcome.stderr),
    )?;
    Ok(BootReport { layers, boot_ms })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_layer_list_from_the_state_file() {
        let output = "base=x\nlayers=layer0:a base:b\nstate=/mnt\n";
        assert_eq!(reported_layers(output, Some(0), "").unwrap(), ["layer0:a", "base:b"]);
    }

    #[test]
    fn a_failed_cat_or_a_file_without_layers_is_an_error_carrying_the_stderr() {
        assert!(
            matches!(reported_layers("layers=a", Some(1), "boom"), Err(BootCheckError::NoLayers(text)) if text == "boom")
        );
        assert!(reported_layers("state=x", Some(0), "").is_err());
        assert!(reported_layers("layers=", Some(0), "").is_err());
    }
}
