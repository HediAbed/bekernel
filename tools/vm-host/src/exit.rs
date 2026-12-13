use host_core::{ExitResult, fatal_result, stopped_result, trap_result, wasi_result};

use crate::events::StopRequest;
use crate::jit::JitCounters;
use crate::scheduler::RunEnd;

pub use host_core::ExitKind;

#[derive(Debug, Clone)]
pub struct ExitReport {
    pub code: i32,
    pub kind: ExitKind,
    pub reason: String,
    pub jit: JitCounters,
    pub switches: u64,
    pub flush_error: Option<String>,
}

impl ExitReport {
    #[must_use]
    pub fn from_run(end: RunEnd, stderr: &str, jit: JitCounters, switches: u64) -> Self {
        let ExitResult { code, reason, kind } = match end {
            RunEnd::Exit(code) => wasi_result(code, stderr),
            RunEnd::Stopped(StopRequest { code, reason }) => stopped_result(code, &reason),
            RunEnd::Fatal(message) => fatal_result(&message),
            RunEnd::Trap(message) => trap_result(&message),
        };
        Self { code, kind, reason, jit, switches, flush_error: None }
    }

    #[must_use]
    pub fn halted_cleanly(&self) -> bool {
        self.kind == ExitKind::Halt && self.code == 0 && self.flush_error.is_none()
    }
}
