use super::protocol::Progress;
use crate::ExitKind;

pub const RESTART_EXIT_CODE: i32 = 2;
const BYTES_PER_MEGABYTE: f64 = 1_000_000.0;
const PREPARING: &str = "Preparing the kernel";
const STARTING: &str = "Starting Linux";

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub message: String,
    pub fraction: Option<f64>,
}

#[allow(clippy::cast_precision_loss)]
fn megabytes(bytes: u64) -> f64 {
    bytes as f64 / BYTES_PER_MEGABYTE
}

#[allow(clippy::cast_precision_loss)]
fn ratio(loaded: u64, total: u64) -> f64 {
    loaded as f64 / total as f64
}

#[must_use]
pub fn describe(progress: &Progress, format_megabytes: impl Fn(f64) -> String) -> Step {
    match progress {
        Progress::Download { loaded, total, .. } => {
            let so_far = format_megabytes(megabytes(*loaded));
            if *total == 0 {
                return Step { message: format!("Downloading the kernel ({so_far})"), fraction: None };
            }
            let whole = format_megabytes(megabytes(*total));
            Step {
                message: format!("Downloading the kernel ({so_far} of {whole})"),
                fraction: Some(ratio(*loaded, *total)),
            }
        }
        Progress::Worker | Progress::Compile | Progress::Compiled { .. } => {
            Step { message: PREPARING.to_owned(), fraction: None }
        }
        Progress::Memory { mib, .. } => {
            Step { message: format!("Allocating {mib} MiB of memory"), fraction: None }
        }
        Progress::Instantiate | Progress::Start => Step { message: STARTING.to_owned(), fraction: None },
    }
}

#[must_use]
pub fn exit_message(kind: ExitKind, reason: &str) -> String {
    match kind {
        ExitKind::Halt => "The desktop was shut down.".to_owned(),
        ExitKind::Panic => "The desktop stopped because of a Linux kernel panic.".to_owned(),
        ExitKind::Trap => "The desktop stopped because of a WebAssembly error.".to_owned(),
        ExitKind::Fatal => format!("The desktop stopped: {reason}"),
        ExitKind::Stopped => "The desktop was stopped.".to_owned(),
    }
}

#[must_use]
pub fn is_restart(kind: ExitKind, code: i32) -> bool {
    kind == ExitKind::Halt && code == RESTART_EXIT_CODE
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    pub jspi: bool,
    pub isolated: bool,
    pub storage: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupportProblem {
    pub what: &'static str,
    pub fix: &'static str,
}

impl SupportProblem {
    #[must_use]
    pub fn line(&self) -> String {
        format!("{} {}", self.what, self.fix)
    }
}

#[must_use]
pub fn support_problems(capabilities: Capabilities) -> Vec<SupportProblem> {
    let mut problems = Vec::new();
    if !capabilities.jspi {
        problems.push(SupportProblem {
            what: "The browser does not support WebAssembly JavaScript Promise Integration (JSPI).",
            fix: "Use a browser that supports this feature, such as Google Chrome.",
        });
    }
    if !capabilities.isolated {
        problems.push(SupportProblem {
            what: "The page is not cross-origin isolated, and shared memory is not available.",
            fix: "Open the page over HTTPS or on the computer that runs the backend. A reverse proxy must forward all response headers of the backend.",
        });
    }
    if !capabilities.storage {
        problems.push(SupportProblem {
            what: "The origin private file system (OPFS), which stores the user disk, is not available.",
            fix: "Use a browser that supports this feature, such as Google Chrome. Private windows are not supported.",
        });
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(value: f64) -> String {
        format!("{value:.0} MB")
    }

    #[test]
    fn a_download_with_a_known_size_shows_both_sizes_and_the_fraction() {
        let step = describe(&Progress::Download { loaded: 5_000_000, total: 20_000_000, done: false }, unit);
        assert_eq!(step.message, "Downloading the kernel (5 MB of 20 MB)");
        assert_eq!(step.fraction, Some(0.25));
    }

    #[test]
    fn a_download_of_unknown_size_shows_only_what_arrived() {
        let step = describe(&Progress::Download { loaded: 3_000_000, total: 0, done: false }, unit);
        assert_eq!(step, Step { message: "Downloading the kernel (3 MB)".to_owned(), fraction: None });
    }

    #[test]
    fn the_other_stages_have_a_fixed_text() {
        let text = |progress: Progress| describe(&progress, unit).message;
        assert_eq!(text(Progress::Worker), "Preparing the kernel");
        assert_eq!(text(Progress::Compile), "Preparing the kernel");
        assert_eq!(text(Progress::Compiled { ms: 1.0 }), "Preparing the kernel");
        assert_eq!(text(Progress::Instantiate), "Starting Linux");
        assert_eq!(text(Progress::Start), "Starting Linux");
        let memory = Progress::Memory { mib: 2048, requested_mib: 4096, failures: Vec::new() };
        assert_eq!(text(memory), "Allocating 2048 MiB of memory");
    }

    #[test]
    fn every_exit_kind_has_its_message_and_only_a_fatal_one_names_its_reason() {
        assert_eq!(exit_message(ExitKind::Halt, "x"), "The desktop was shut down.");
        assert_eq!(
            exit_message(ExitKind::Panic, "x"),
            "The desktop stopped because of a Linux kernel panic."
        );
        assert_eq!(exit_message(ExitKind::Trap, "x"), "The desktop stopped because of a WebAssembly error.");
        assert_eq!(exit_message(ExitKind::Fatal, "no memory"), "The desktop stopped: no memory");
        assert_eq!(exit_message(ExitKind::Stopped, "x"), "The desktop was stopped.");
    }

    #[test]
    fn only_a_halt_with_the_restart_code_restarts_the_page() {
        assert!(is_restart(ExitKind::Halt, 2));
        assert!(!is_restart(ExitKind::Halt, 0));
        assert!(!is_restart(ExitKind::Fatal, 2));
    }

    #[test]
    fn a_complete_browser_has_no_problem_and_each_missing_piece_has_its_own() {
        let full = Capabilities { jspi: true, isolated: true, storage: true };
        assert_eq!(support_problems(full), Vec::new());
        let none = Capabilities { jspi: false, isolated: false, storage: false };
        assert_eq!(support_problems(none).len(), 3);
        assert!(
            support_problems(Capabilities { isolated: false, ..full })[0]
                .line()
                .contains("cross-origin isolated")
        );
    }
}
