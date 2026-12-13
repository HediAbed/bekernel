use vm_host::Guest;

use super::apps::App;
use super::failure::{Outcome, ensure, ensure_eq};
use super::session::run_as_user_checked;

const PROBE_DIRECTORY: &str = "/tmp/chromium-launch-probe";
const FAKE_BROWSER: &str = "/tmp/chromium-launch-probe/chromium";
const DEBIAN_WRAPPER: &str = "/usr/bin/chromium";
const DESKTOP_LAUNCHER: &str = "/usr/local/libexec/desktop/start-chromium";
const WRAPPER_BROWSER_LINE: &str = "^LIBDIR=.*";
const LAUNCHER_BROWSER_LINE: &str = "^chromium_binary=.*";
const ARGUMENTS_END: &str = "---";
const WRAPPER_VARIABLES: [&str; 3] = ["CHROME_", "GOOGLE_", "CHROMIUM_FLAGS="];
const FAKE_BROWSER_SCRIPT: &str = "#!/bin/sh\nprintf '%s\\n' \"$@\"\necho ---\nenv\n";

#[derive(Debug, PartialEq, Eq)]
struct Report {
    argument_lines: Vec<String>,
    environment: Vec<String>,
}

fn parse_report(report: &str) -> Report {
    let lines: Vec<&str> = report.lines().filter(|line| !line.is_empty()).collect();
    let end = lines.iter().position(|line| *line == ARGUMENTS_END).unwrap_or(lines.len());
    let mut environment: Vec<String> = lines
        .iter()
        .skip(end + 1)
        .filter(|line| WRAPPER_VARIABLES.iter().any(|prefix| line.starts_with(prefix)))
        .map(|line| (*line).to_owned())
        .collect();
    environment.sort();
    Report { argument_lines: lines[..end].iter().map(|line| (*line).to_owned()).collect(), environment }
}

fn install_fake_browser(guest: &Guest) -> Outcome {
    run_as_user_checked(
        guest,
        &format!(
            "mkdir -p {PROBE_DIRECTORY} && cat >{FAKE_BROWSER} <<'FAKE'\n{FAKE_BROWSER_SCRIPT}FAKE\nchmod +x {FAKE_BROWSER}"
        ),
    )?;
    Ok(())
}

fn report_of_script(
    guest: &Guest,
    (name, original): (&str, &str),
    (browser_line, replacement): (&str, &str),
    target: &str,
) -> Outcome<Report> {
    let copy = format!("{PROBE_DIRECTORY}/{name}");
    run_as_user_checked(guest, &format!("sed 's|{browser_line}|{replacement}|' {original} >{copy}"))?;
    Ok(parse_report(&run_as_user_checked(guest, &format!("sh {copy} {target}"))?))
}

pub fn assert_launcher_passes_what_the_debian_wrapper_passes(guest: &Guest, app: App) -> Outcome {
    install_fake_browser(guest)?;
    let wrapper = report_of_script(
        guest,
        ("wrapper", DEBIAN_WRAPPER),
        (WRAPPER_BROWSER_LINE, &format!("LIBDIR={PROBE_DIRECTORY}")),
        app.target,
    )?;
    let launcher = report_of_script(
        guest,
        ("launcher", DESKTOP_LAUNCHER),
        (LAUNCHER_BROWSER_LINE, &format!("chromium_binary={FAKE_BROWSER}")),
        app.target,
    )?;
    ensure(wrapper.argument_lines.len() > 1, || "the Debian wrapper reported no arguments".to_owned())?;
    ensure_eq(&launcher.argument_lines, &wrapper.argument_lines, || {
        "the launcher passes other arguments than the Debian wrapper".to_owned()
    })?;
    ensure_eq(&launcher.environment, &wrapper.environment, || {
        "the launcher sets other variables than the Debian wrapper".to_owned()
    })
}
