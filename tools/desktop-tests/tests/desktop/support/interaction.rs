use std::time::{Duration, Instant};

use vm_host::Guest;

use super::failure::Outcome;
use super::session::{SESSION_BUS_FROM_XFCE, SUCCESS, run_as_user, run_as_user_checked};
use super::waiting::wait_for;

pub fn run_in_session(guest: &Guest, script: &str) -> Outcome<String> {
    run_as_user_checked(guest, &format!("{SESSION_BUS_FROM_XFCE}; {script}"))
}

pub fn launch(guest: &Guest, command: &str, log_name: &str) -> Outcome {
    run_in_session(guest, &format!("setsid -f {command} >\"$HOME/{log_name}.log\" 2>&1 </dev/null"))?;
    Ok(())
}

pub fn has_window(guest: &Guest, criteria: &[&str]) -> Outcome<bool> {
    let result = run_as_user(guest, &format!("wlrctl toplevel find {}", criteria.join(" ")))?;
    Ok(result.exit_code == Some(SUCCESS))
}

pub fn time_until_window(
    timeout: Duration,
    what: &str,
    mut shown: impl FnMut() -> Outcome<bool>,
) -> Outcome<Duration> {
    let started = Instant::now();
    wait_for(what, timeout, || Ok(shown()?.then_some(())))?;
    Ok(started.elapsed())
}
