use std::time::Duration;

use vm_host::{ExecOptions, ExecResult, Guest};

use super::failure::{Outcome, fail};
use super::machine::ROOT_USER;
use super::waiting::wait_for;

pub const SUCCESS: i32 = 0;
const AS_SESSION_USER: &str = "/usr/local/libexec/desktop/run-as-user";
const SESSION_WAYLAND_DISPLAY: &str = "WAYLAND_DISPLAY=wayland-0";
pub const SESSION_BUS_FROM_XFCE: &str = r#"export "$(tr "\0" "\n" < /proc/"$(pgrep -xo xfce4-session)"/environ | grep ^DBUS_SESSION_BUS_ADDRESS=)""#;
const SESSION_STATE_QUERY: &str = "dbus-send --session --print-reply=literal --dest=org.xfce.SessionManager /org/xfce/SessionManager org.xfce.Session.Manager.GetState";
const SESSION_STATE_IDLE: &str = "uint32 1";
const WELCOME_TITLE: &str = "Welcome.txt";
const SESSION_PROCESS_COUNT: u32 = 4;
pub const SESSION_PROCESSES: [&str; SESSION_PROCESS_COUNT as usize] =
    ["labwc", "xfce4-session", "xfce4-panel", "xfdesktop"];
pub const SESSION_TIMEOUT: Duration = Duration::from_secs(180);
pub const WELCOME_TIMEOUT: Duration = Duration::from_secs(60);

pub fn run_as_user(guest: &Guest, script: &str) -> Outcome<ExecResult> {
    let args = ["env", SESSION_WAYLAND_DISPLAY, "/bin/sh", "-c", script];
    Ok(guest.exec(AS_SESSION_USER, &args, &ExecOptions::as_user(ROOT_USER))?)
}

pub fn run_as_user_checked(guest: &Guest, script: &str) -> Outcome<String> {
    let result = run_as_user(guest, script)?;
    if result.exit_code != Some(SUCCESS) {
        return fail(format!("{script}: exit {:?}: {}", result.exit_code, result.stderr.trim()));
    }
    Ok(result.stdout)
}

pub fn is_session_idle(guest: &Guest) -> Outcome<bool> {
    let result = run_as_user(guest, &format!("{SESSION_BUS_FROM_XFCE}; {SESSION_STATE_QUERY}"))?;
    Ok(result.exit_code == Some(SUCCESS) && result.stdout.trim() == SESSION_STATE_IDLE)
}

pub fn is_running(guest: &Guest, program: &str) -> Outcome<bool> {
    let result = guest.exec("/usr/bin/pgrep", &["-x", program], &ExecOptions::default())?;
    Ok(result.exit_code == Some(SUCCESS))
}

pub fn window_list(guest: &Guest) -> Outcome<String> {
    run_as_user_checked(guest, "wlrctl toplevel list")
}

pub fn wait_for_ready_session(guest: &Guest) -> Outcome {
    for program in SESSION_PROCESSES {
        wait_for(&format!("{program} running"), SESSION_TIMEOUT, || {
            Ok(is_running(guest, program)?.then_some(()))
        })?;
    }
    wait_for("session manager idle", SESSION_TIMEOUT, || Ok(is_session_idle(guest)?.then_some(())))
}

pub fn wait_for_welcome(guest: &Guest) -> Outcome {
    wait_for("the welcome file", WELCOME_TIMEOUT, || {
        Ok(window_list(guest)?.contains(WELCOME_TITLE).then_some(()))
    })
}
