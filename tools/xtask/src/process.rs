use std::env;
use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::XtaskError;
use crate::capture::Capture;
use crate::group::Group;
use crate::kernel_jobs;
use crate::workspace::{STATIC_TARGET, WASM_TARGET, Workspace};

const CARGO_VARIABLE: &str = "CARGO";
const CARGO: &str = "cargo";
const TEST_THREADS_FLAG: &str = "--test-threads";
const PARALLEL_DESKTOP_MACHINES: usize = 4;
const ONE_DESKTOP_MACHINE: usize = 1;
const DESKTOP_TEST_PACKAGE: &str = "bekernel-desktop-tests";
const DESKTOP_TEST_TARGET: &str = "desktop";
const SUITE_FUNCTION: &str = "run";
const KERNEL_VARIABLE: &str = "BEKERNEL_KERNEL";
const SMP_KERNEL_VARIABLE: &str = "BEKERNEL_SMP_KERNEL";
const BUILD_DESKTOP_TESTS: [&str; 10] = [
    "test",
    "--profile",
    VM_PROFILE,
    "--locked",
    "--package",
    DESKTOP_TEST_PACKAGE,
    "--test",
    DESKTOP_TEST_TARGET,
    "--no-run",
    "--quiet",
];
const RUN_DESKTOP_TESTS: [&str; 8] = [
    "test",
    "--profile",
    VM_PROFILE,
    "--locked",
    "--package",
    DESKTOP_TEST_PACKAGE,
    "--test",
    DESKTOP_TEST_TARGET,
];
const ARGUMENTS_SEPARATOR: &str = "--";
const IGNORED_EXACT_FLAGS: [&str; 3] = ["--ignored", "--exact", "--quiet"];
const LIST_FLAGS: [&str; 2] = ["--list", "--ignored"];
const LISTED_TEST_SUFFIX: &str = ": test";
const TEST_RESULT_PREFIX: &str = "test result: ok. ";
const PASSED_SUFFIX: &str = " passed";
const SUITE_PROGRAM: &str = "the desktop tests";
const SERVER_PACKAGE: &str = "bekernel-server";
const SERVE: [&str; 6] = ["run", "--release", "--locked", "--package", SERVER_PACKAGE, "--"];
const BUILD_STATIC_SERVER: [&str; 7] =
    ["build", "--release", "--locked", "--target", STATIC_TARGET, "--package", SERVER_PACKAGE];
pub const TAR: &str = "tar";
const SITE_FLAG: &str = "--site";
const LAYERS_FLAG: &str = "--layers";
const PORT_FLAG: &str = "--port";
const BUILD_DEVICE: [&str; 5] = ["build", "--release", "--locked", "--target", WASM_TARGET];
const PACKAGE_FLAG: &str = "--package";
const VM_HOST_PACKAGE: &str = "bekernel-vm-host";
const VM_PROFILE: &str = "vm";
const BOOT_CHECK_COMMAND: &str = "boot-check";
const RUN_JOB_COMMAND: &str = "run-job";
const KERNEL_FLAG: &str = "--kernel";
const SMP_KERNEL_FLAG: &str = "--smp-kernel";
const BOOT_LAYERS_FLAG: &str = "--layers";
const BUILD_VM_HOST: [&str; 6] = ["build", "--profile", VM_PROFILE, "--locked", "--package", VM_HOST_PACKAGE];
const LAYERS_VARIABLE: &str = "BEKERNEL_LAYERS";
const EROFS_TOOLS_VARIABLE: &str = "BEKERNEL_EROFS_TOOLS";
const SCREENSHOTS_VARIABLE: &str = "BEKERNEL_SCREENSHOTS";
const XTASK_VARIABLE: &str = "BEKERNEL_XTASK";
const POLL_INTERVAL: Duration = Duration::from_millis(50);
const CARGO_DEADLINE: Duration = Duration::from_mins(30);
const BOOT_DEADLINE: Duration = Duration::from_mins(3);
const DESKTOP_BATCH_DEADLINE: Duration = Duration::from_mins(30);
const DESKTOP_LISTING_DEADLINE: Duration = Duration::from_mins(2);
const OUTPUT_GRACE: Duration = Duration::from_millis(500);
const KERNEL_BUILD_DEADLINE: Duration = Duration::from_mins(180);

fn wait_until(
    child: &mut Child,
    group: &Group,
    program: &str,
    end: Instant,
) -> Result<Option<ExitStatus>, XtaskError> {
    let failed = |source| XtaskError::Spawn { program: program.to_owned(), source };
    loop {
        if let Some(status) = child.try_wait().map_err(failed)? {
            return Ok(Some(status));
        }
        if Instant::now() >= end {
            group.kill().map_err(failed)?;
            child.wait().map_err(failed)?;
            return Ok(None);
        }
        thread::sleep(POLL_INTERVAL);
    }
}

pub fn run(mut command: Command, program: &str, deadline: Duration) -> Result<String, XtaskError> {
    let failed = |source| XtaskError::Spawn { program: program.to_owned(), source };
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(failed)?;
    let group = Group::of(&child);
    let stdout = Capture::start(child.stdout.take());
    let stderr = Capture::start(child.stderr.take());
    let status = wait_until(&mut child, &group, program, Instant::now() + deadline)?;
    group.kill().map_err(failed)?;
    let until = Instant::now() + OUTPUT_GRACE;
    let stdout = stdout.text(program, until)?;
    let output = format!("{stdout}{}", stderr.text(program, until)?).trim().to_owned();
    let program = program.to_owned();
    match status {
        Some(status) if status.success() => Ok(stdout),
        Some(_) => Err(XtaskError::Tool { program, output }),
        None => Err(XtaskError::TimedOut { program, deadline, output }),
    }
}

fn cargo_program() -> OsString {
    env::var_os(CARGO_VARIABLE).unwrap_or_else(|| OsString::from(CARGO))
}

pub fn cargo(root: &Path, arguments: &[&str]) -> Result<String, XtaskError> {
    let mut command = Command::new(cargo_program());
    command.current_dir(root).args(arguments);
    run(command, &format!("{CARGO} {}", arguments.join(" ")), CARGO_DEADLINE)
}

pub fn tool(
    directory: &Path,
    program: &str,
    arguments: &[&str],
    deadline: Duration,
) -> Result<String, XtaskError> {
    let mut command = Command::new(program);
    command.current_dir(directory).args(arguments);
    run(command, &format!("{program} {}", arguments.join(" ")), deadline)
}

pub fn serve(workspace: &Workspace, site: &Path, port: u16) -> XtaskError {
    let source = Command::new(cargo_program())
        .current_dir(&workspace.root)
        .args(SERVE)
        .arg(SITE_FLAG)
        .arg(site)
        .arg(LAYERS_FLAG)
        .arg(workspace.layers_directory())
        .arg(PORT_FLAG)
        .arg(port.to_string())
        .exec();
    XtaskError::Spawn { program: CARGO.to_owned(), source }
}

pub fn build_static_server(workspace: &Workspace) -> Result<PathBuf, XtaskError> {
    cargo(&workspace.root, &BUILD_STATIC_SERVER)?;
    Ok(workspace.static_server_binary())
}

pub fn build_device(workspace: &Workspace, package: &str) -> Result<PathBuf, XtaskError> {
    let arguments: Vec<&str> = BUILD_DEVICE.iter().copied().chain([PACKAGE_FLAG, package]).collect();
    cargo(&workspace.root, &arguments)?;
    Ok(workspace.wasm_artifact(package))
}

pub fn build_script(
    workspace: &Workspace,
    environment: &[(&str, Option<String>)],
    steps: &[&str],
) -> Result<String, XtaskError> {
    let script = workspace.root.join(workspace.settings.kernel.build_script.as_str());
    let mut command = Command::new(&script);
    command.current_dir(&workspace.root).args(steps);
    for (name, value) in environment {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    run(command, &script.to_string_lossy(), KERNEL_BUILD_DEADLINE)
}

fn vm_host(workspace: &Workspace) -> Result<PathBuf, XtaskError> {
    cargo(&workspace.root, &BUILD_VM_HOST)?;
    Ok(workspace.vm_binary())
}

fn vm_command(workspace: &Workspace, subcommand: &str) -> Result<Command, XtaskError> {
    let binary = vm_host(workspace)?;
    kernel_jobs::derive_smp_kernel(&workspace.kernel_bundle(), &workspace.smp_kernel())?;
    let mut command = Command::new(binary);
    command.arg(subcommand);
    Ok(command)
}

fn kernel_flags(command: &mut Command, workspace: &Workspace) {
    command.arg(KERNEL_FLAG).arg(workspace.kernel_bundle()).arg(SMP_KERNEL_FLAG).arg(workspace.smp_kernel());
}

pub fn boot(workspace: &Workspace) -> Result<String, XtaskError> {
    let mut command = vm_command(workspace, BOOT_CHECK_COMMAND)?;
    kernel_flags(&mut command, workspace);
    command.arg(BOOT_LAYERS_FLAG).arg(workspace.layers_directory());
    Ok(run(command, BOOT_CHECK_COMMAND, BOOT_DEADLINE)?.trim().to_owned())
}

pub fn run_vm_job(workspace: &Workspace, job_file: &Path, deadline: Duration) -> Result<String, XtaskError> {
    let mut command = vm_command(workspace, RUN_JOB_COMMAND)?;
    command.arg(job_file);
    kernel_flags(&mut command, workspace);
    run(command, RUN_JOB_COMMAND, deadline)
}

fn test_runner_flag(flag: &str, value: impl std::fmt::Display) -> String {
    format!("{flag}={value}")
}

fn desktop_suite_arguments(suites: &[String], machines: usize) -> Vec<String> {
    IGNORED_EXACT_FLAGS
        .iter()
        .map(|flag| (*flag).to_owned())
        .chain([test_runner_flag(TEST_THREADS_FLAG, machines)])
        .chain(suites.iter().map(|suite| suite_test(suite)))
        .collect()
}

fn suite_test(suite: &str) -> String {
    format!("{suite}::{SUITE_FUNCTION}")
}

fn unusable_suites(requested: &[String], listed: &[String]) -> Option<String> {
    let options = requested.iter().find(|suite| suite.starts_with('-'));
    if let Some(option) = options {
        return Some(format!("the name of the test suite {option} starts with a hyphen"));
    }
    let unknown = requested.iter().find(|suite| !listed.contains(&suite_test(suite)));
    unknown.map(|suite| format!("the test suite {suite} does not exist, the test suites are {listed:?}"))
}

fn listed_suites(listing: &str) -> Vec<String> {
    listing.lines().filter_map(|line| line.strip_suffix(LISTED_TEST_SUFFIX)).map(str::to_owned).collect()
}

fn suites_passed(output: &str) -> usize {
    output
        .lines()
        .filter_map(|line| line.strip_prefix(TEST_RESULT_PREFIX))
        .filter_map(|rest| rest.split_once(PASSED_SUFFIX))
        .filter_map(|(count, _)| count.parse::<usize>().ok())
        .sum()
}

fn check_suites(workspace: &Workspace, suites: &[String]) -> Result<(), XtaskError> {
    let mut command = Command::new(cargo_program());
    command.current_dir(&workspace.root).args(RUN_DESKTOP_TESTS).arg(ARGUMENTS_SEPARATOR).args(LIST_FLAGS);
    let listing = run(command, SUITE_PROGRAM, DESKTOP_LISTING_DEADLINE)?;
    match unusable_suites(suites, &listed_suites(&listing)) {
        Some(output) => Err(XtaskError::Tool { program: SUITE_PROGRAM.to_owned(), output }),
        None => Ok(()),
    }
}

fn check_every_suite_ran(suites: &[String], output: &str) -> Result<(), XtaskError> {
    let passed = suites_passed(output);
    if passed == suites.len() {
        return Ok(());
    }
    let output = format!("{passed} of {} test suites passed:\n{output}", suites.len());
    Err(XtaskError::Tool { program: SUITE_PROGRAM.to_owned(), output })
}

fn run_desktop_suites(
    workspace: &Workspace,
    erofs_tools: &Path,
    suites: &[String],
    machines: usize,
) -> Result<String, XtaskError> {
    if suites.is_empty() {
        return Ok(String::new());
    }
    cargo(&workspace.root, &BUILD_DESKTOP_TESTS)?;
    check_suites(workspace, suites)?;
    kernel_jobs::derive_smp_kernel(&workspace.kernel_bundle(), &workspace.smp_kernel())?;
    let mut command = Command::new(cargo_program());
    command
        .current_dir(&workspace.root)
        .env(KERNEL_VARIABLE, workspace.kernel_bundle())
        .env(SMP_KERNEL_VARIABLE, workspace.smp_kernel())
        .env(LAYERS_VARIABLE, workspace.layers_directory())
        .env(EROFS_TOOLS_VARIABLE, erofs_tools)
        .env(SCREENSHOTS_VARIABLE, workspace.screenshot_directory())
        .env(
            XTASK_VARIABLE,
            env::current_exe()
                .map_err(|source| XtaskError::Spawn { program: XTASK_VARIABLE.to_owned(), source })?,
        )
        .args(RUN_DESKTOP_TESTS)
        .arg(ARGUMENTS_SEPARATOR)
        .args(desktop_suite_arguments(suites, machines));
    let output = run(command, SUITE_PROGRAM, DESKTOP_BATCH_DEADLINE)?;
    check_every_suite_ran(suites, &output)?;
    Ok(output)
}

pub fn desktop_tests(workspace: &Workspace, erofs_tools: &Path) -> Result<String, XtaskError> {
    let settings = &workspace.settings.image;
    let suites = run_desktop_suites(workspace, erofs_tools, &settings.suites, PARALLEL_DESKTOP_MACHINES)?;
    let timed_suites =
        run_desktop_suites(workspace, erofs_tools, &settings.timed_suites, ONE_DESKTOP_MACHINE)?;
    Ok(format!("{suites}{timed_suites}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHELL: &str = "sh";
    const SHELL_COMMAND: &str = "-c";
    const SHORT_DEADLINE: Duration = Duration::from_millis(200);
    const LONG_DEADLINE: Duration = Duration::from_secs(30);
    const PROMPT_RETURN: Duration = Duration::from_secs(10);

    fn shell(script: &str, deadline: Duration) -> Result<String, XtaskError> {
        let mut command = Command::new(SHELL);
        command.args([SHELL_COMMAND, script]);
        run(command, SHELL, deadline)
    }

    #[test]
    fn returns_what_a_tool_printed() {
        assert_eq!(shell("printf out; printf err >&2", LONG_DEADLINE).unwrap(), "out");
    }

    #[test]
    fn reports_a_failed_tool_with_both_of_its_streams() {
        let error = shell("printf out; printf err >&2; exit 3", LONG_DEADLINE).unwrap_err();
        assert!(matches!(error, XtaskError::Tool { ref output, .. } if output == "outerr"), "{error}");
    }

    #[test]
    fn stops_a_tool_that_outlives_its_deadline() {
        let started = Instant::now();
        let error = shell("printf before; exec sleep 30", SHORT_DEADLINE).unwrap_err();
        assert!(matches!(error, XtaskError::TimedOut { ref output, .. } if output == "before"), "{error}");
        assert!(started.elapsed() < LONG_DEADLINE);
    }

    #[test]
    fn stops_the_children_of_a_tool_that_outlives_its_deadline() {
        let started = Instant::now();
        let error = shell("printf before; sleep 30; printf after", SHORT_DEADLINE).unwrap_err();
        assert!(matches!(error, XtaskError::TimedOut { ref output, .. } if output == "before"), "{error}");
        assert!(started.elapsed() < PROMPT_RETURN, "{:?}", started.elapsed());
    }

    #[test]
    fn reports_the_deadline_exactly() {
        let error = shell("sleep 30", SHORT_DEADLINE).unwrap_err();
        assert!(error.to_string().contains("did not finish within 200ms"), "{error}");
    }

    #[test]
    fn stops_a_child_left_running_by_a_tool_that_finished() {
        let started = Instant::now();
        assert_eq!(shell("printf done; sleep 30 &", LONG_DEADLINE).unwrap(), "done");
        assert!(started.elapsed() < PROMPT_RETURN, "{:?}", started.elapsed());
    }

    #[test]
    fn returns_within_a_grace_period_when_a_child_left_its_group() {
        let started = Instant::now();
        let output = shell("printf done; setsid sleep 30 &", LONG_DEADLINE).unwrap();
        assert_eq!(output, "done");
        assert!(started.elapsed() < PROMPT_RETURN, "{:?}", started.elapsed());
    }

    #[test]
    fn survives_more_output_than_a_pipe_holds() {
        let printed = shell(
            "head -c 300000 /dev/zero | tr '\\0' x; head -c 300000 /dev/zero | tr '\\0' y >&2",
            LONG_DEADLINE,
        );
        assert_eq!(printed.unwrap().len(), 300_000);
    }

    #[test]
    fn reports_a_tool_that_does_not_exist() {
        let error = run(Command::new("bekernel-no-such-tool"), "missing", LONG_DEADLINE).unwrap_err();
        assert!(matches!(error, XtaskError::Spawn { .. }), "{error}");
    }

    #[test]
    fn builds_the_desktop_suite_arguments_from_their_constants() {
        let suites = ["desktop".to_owned(), "layers".to_owned()];
        assert_eq!(
            desktop_suite_arguments(&suites, PARALLEL_DESKTOP_MACHINES),
            ["--ignored", "--exact", "--quiet", "--test-threads=4", "desktop::run", "layers::run"]
        );
    }

    fn names(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn a_suite_that_reads_as_an_option_or_is_not_listed_is_refused() {
        let listed = listed_suites("desktop::run: test\nlayers::run: test\nsupport::tar::tests::x: test\n");
        assert_eq!(listed, ["desktop::run", "layers::run", "support::tar::tests::x"]);
        assert!(unusable_suites(&names(&["desktop", "layers"]), &listed).is_none());
        assert!(unusable_suites(&names(&["--include-ignored"]), &listed).unwrap().contains("hyphen"));
        assert!(unusable_suites(&names(&["desktopp"]), &listed).unwrap().contains("desktopp"));
    }

    #[test]
    fn a_batch_where_fewer_suites_passed_than_were_requested_fails() {
        let suites = names(&["desktop", "layers"]);
        let quiet = "\nrunning 2 tests\n..\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 3 filtered out; finished in 1.00s\n";
        assert!(check_every_suite_ran(&suites, quiet).is_ok());
        let nothing = "\nrunning 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 5 filtered out\n";
        assert!(check_every_suite_ran(&suites, nothing).is_err());
        assert!(check_every_suite_ran(&suites, "").is_err());
    }
}
