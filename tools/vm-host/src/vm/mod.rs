mod config;
mod error;
mod ram;
mod run;

use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub use config::{DiskSpec, VmConfig, VsockHandler};
pub use error::VmError;

use crate::events::{Remote, StopRequest};
use crate::exit::ExitReport;

const MACHINE_THREAD: &str = "bekernel-cpu0";
const MACHINE_STACK_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug)]
pub struct RunningVm {
    remote: Remote,
    finished: Receiver<Result<ExitReport, VmError>>,
    thread: Option<JoinHandle<()>>,
}

pub fn start(config: VmConfig) -> Result<RunningVm, VmError> {
    let (ready, started) = channel();
    let (done, finished) = channel();
    let thread = thread::Builder::new()
        .name(MACHINE_THREAD.to_owned())
        .stack_size(MACHINE_STACK_BYTES)
        .spawn(move || match run::run(&config, &ready) {
            Ok(report) => {
                let _ = done.send(Ok(report));
            }
            Err(error) => {
                let _ = done.send(Err(VmError::Failed(error.to_string())));
                let _ = ready.send(Err(error));
            }
        })
        .map_err(VmError::Thread)?;
    let remote = started.recv().map_err(|_| VmError::EndedEarly)??;
    Ok(RunningVm { remote, finished, thread: Some(thread) })
}

impl RunningVm {
    #[must_use]
    pub fn remote(&self) -> Remote {
        self.remote.clone()
    }

    pub fn stop(&self, code: i32, reason: &str) {
        let _ = self.remote.stop(StopRequest { code, reason: reason.to_owned() });
    }

    pub fn wait_timeout(&mut self, timeout: Duration) -> Option<Result<ExitReport, VmError>> {
        match self.finished.recv_timeout(timeout) {
            Ok(outcome) => Some(outcome),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some(Err(VmError::EndedEarly)),
        }
    }

    pub fn wait(mut self) -> Result<ExitReport, VmError> {
        let outcome = self.finished.recv().unwrap_or(Err(VmError::EndedEarly));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        outcome
    }
}
