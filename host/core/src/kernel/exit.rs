pub const EXIT_PANIC: i32 = 253;
pub const TRAP_CODE: i32 = 254;
pub const FATAL_CODE: i32 = 255;
pub const STOPPED_REASON: &str = "stopped by the host";
pub const STDERR_TAIL_CHARS: usize = 4096;
const HALT_REASON: &str = "halt";
const PANIC_PREFIX: &str = "panic: ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitKind {
    Halt,
    Panic,
    Trap,
    Fatal,
    Stopped,
}

impl ExitKind {
    pub const ALL: [Self; 5] = [Self::Halt, Self::Panic, Self::Trap, Self::Fatal, Self::Stopped];

    #[must_use]
    pub const fn code(self) -> u32 {
        self as u32
    }

    #[must_use]
    pub fn from_code(code: u32) -> Option<Self> {
        Self::ALL.get(code as usize).copied()
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Halt => "halt",
            Self::Panic => "panic",
            Self::Trap => "trap",
            Self::Fatal => "fatal",
            Self::Stopped => "stopped",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExitResult {
    pub code: i32,
    pub reason: String,
    pub kind: ExitKind,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub log: Option<String>,
    pub result: Option<ExitResult>,
}

#[derive(Debug, Default)]
pub struct StderrTail {
    text: String,
}

impl StderrTail {
    pub fn push(&mut self, bytes: &[u8]) {
        self.text.push_str(&String::from_utf8_lossy(bytes));
        let excess = self.text.chars().count().saturating_sub(STDERR_TAIL_CHARS);
        if excess > 0 {
            let cut = self.text.char_indices().nth(excess).map_or(self.text.len(), |(at, _)| at);
            self.text.drain(..cut);
        }
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

#[must_use]
pub fn wasi_result(code: i32, stderr_tail: &str) -> ExitResult {
    if code == EXIT_PANIC {
        let reason = format!("{PANIC_PREFIX}{}", stderr_tail.trim());
        return ExitResult { code, reason, kind: ExitKind::Panic };
    }
    ExitResult { code, reason: HALT_REASON.to_owned(), kind: ExitKind::Halt }
}

#[must_use]
pub fn fatal_result(message: &str) -> ExitResult {
    ExitResult { code: FATAL_CODE, reason: message.to_owned(), kind: ExitKind::Fatal }
}

#[must_use]
pub fn trap_result(reason: &str) -> ExitResult {
    ExitResult { code: TRAP_CODE, reason: reason.to_owned(), kind: ExitKind::Trap }
}

#[must_use]
pub fn stopped_result(code: i32, reason: &str) -> ExitResult {
    ExitResult { code, reason: reason.to_owned(), kind: ExitKind::Stopped }
}

#[derive(Debug, Default)]
pub struct Lifecycle {
    result: Option<ExitResult>,
    stderr: StderrTail,
}

impl Lifecycle {
    #[must_use]
    pub fn is_over(&self) -> bool {
        self.result.is_some()
    }

    pub fn keep_stderr(&mut self, bytes: &[u8]) {
        self.stderr.push(bytes);
    }

    pub fn wasi_exit(&mut self, code: i32) -> Report {
        let result = wasi_result(code, self.stderr.text());
        let log = (result.kind == ExitKind::Panic)
            .then(|| format!("[host] kernel panic: {}", self.stderr.text().trim()));
        self.finish(log, result)
    }

    pub fn fatal(&mut self, message: &str) -> Report {
        self.finish(Some(format!("[host] fatal: {message}")), fatal_result(message))
    }

    pub fn trap(&mut self, described: &str, reason: &str) -> Report {
        self.finish(Some(format!("[host] wasm trap: {described}")), trap_result(reason))
    }

    pub fn stop(&mut self, code: Option<i32>, reason: Option<&str>) -> Report {
        self.finish(None, stopped_result(code.unwrap_or_default(), reason.unwrap_or(STOPPED_REASON)))
    }

    fn finish(&mut self, log: Option<String>, result: ExitResult) -> Report {
        if self.result.is_some() {
            return Report { log, result: None };
        }
        self.result = Some(result.clone());
        Report { log, result: Some(result) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_code_reports_the_trimmed_stderr_tail_and_a_halt_does_not_log() {
        let mut life = Lifecycle::default();
        life.keep_stderr(b"  Kernel panic - not syncing\n");
        let report = life.wasi_exit(EXIT_PANIC);
        assert_eq!(report.log.as_deref(), Some("[host] kernel panic: Kernel panic - not syncing"));
        let result = report.result.unwrap();
        assert_eq!((result.kind, result.code), (ExitKind::Panic, EXIT_PANIC));
        assert_eq!(result.reason, "panic: Kernel panic - not syncing");

        let mut halted = Lifecycle::default();
        let report = halted.wasi_exit(0);
        assert_eq!(report.log, None);
        assert_eq!(report.result.unwrap().kind, ExitKind::Halt);
    }

    #[test]
    fn the_first_result_wins_but_a_later_cause_is_still_logged() {
        let mut life = Lifecycle::default();
        assert!(life.stop(Some(3), Some("done")).result.is_some());
        let later = life.fatal("late");
        assert_eq!(later.log.as_deref(), Some("[host] fatal: late"));
        assert_eq!(later.result, None);
        assert!(life.is_over());
    }

    #[test]
    fn a_stop_without_arguments_says_the_host_stopped_the_machine() {
        let mut life = Lifecycle::default();
        let result = life.stop(None, None).result.unwrap();
        assert_eq!(
            (result.code, result.reason.as_str(), result.kind),
            (0, STOPPED_REASON, ExitKind::Stopped)
        );
    }

    #[test]
    fn a_trap_keeps_its_described_text_for_the_log_and_its_short_text_as_the_reason() {
        let mut life = Lifecycle::default();
        let report = life.trap("RuntimeError: unreachable\n at x", "RuntimeError: unreachable");
        assert_eq!(report.log.as_deref(), Some("[host] wasm trap: RuntimeError: unreachable\n at x"));
        let result = report.result.unwrap();
        assert_eq!((result.code, result.reason.as_str()), (TRAP_CODE, "RuntimeError: unreachable"));
    }

    #[test]
    fn the_stderr_tail_keeps_the_last_characters_only() {
        let mut tail = StderrTail::default();
        tail.push("é".repeat(STDERR_TAIL_CHARS).as_bytes());
        tail.push(b"end");
        assert_eq!(tail.text().chars().count(), STDERR_TAIL_CHARS);
        assert!(tail.text().ends_with("end"));
        assert!(tail.text().starts_with('é'));
    }
}
