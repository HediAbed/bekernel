use std::time::{Duration, Instant};

use vm_host::{ExecOptions, Guest};

use crate::support::clipboard::{send_to_guest, wait_for_clipboard_channel, wait_for_guest_clipboard};
use crate::support::failure::{Outcome, ensure, ensure_eq, fail};
use crate::support::machine::{DESKTOP_DISPLAY, DesktopOptions, ROOT_USER, boot_desktop};
use crate::support::session::{SESSION_PROCESSES, SUCCESS, is_running, wait_for_ready_session};
use crate::support::suite::run_suite;

const DESKTOP_SERVICE: &str = "/etc/init.d/desktop";
const SERVICE_STOP_BUDGET: Duration = Duration::from_secs(15);
const TEXT_FROM_HOST: &str = "text from the host: héllo, 日本語";

fn timed_service_action(guest: &Guest, action: &str) -> Outcome<Duration> {
    let started = Instant::now();
    let result = guest.exec(DESKTOP_SERVICE, &[action], &ExecOptions::as_user(ROOT_USER))?;
    if result.exit_code != Some(SUCCESS) {
        return fail(format!(
            "{DESKTOP_SERVICE} {action}: exit {:?}: {}",
            result.exit_code,
            result.stderr.trim()
        ));
    }
    Ok(started.elapsed())
}

#[test]
#[ignore = "boots the desktop image, cargo xtask desktop-tests runs it"]
fn run() -> Result<(), String> {
    run_suite("service", |steps| {
        let guest = boot_desktop(&steps.stops(), DESKTOP_DISPLAY, DesktopOptions::default(), None)?;
        steps.step("stops the whole desktop with its service and starts it again", || {
            wait_for_ready_session(&guest)?;
            let stopped = timed_service_action(&guest, "stop")?;
            ensure(stopped < SERVICE_STOP_BUDGET, || format!("stop took {} ms", stopped.as_millis()))?;
            for program in SESSION_PROCESSES {
                ensure_eq(&is_running(&guest, program)?, &false, || format!("{program} survived the stop"))?;
            }
            timed_service_action(&guest, "start")?;
            wait_for_ready_session(&guest)?;
            wait_for_clipboard_channel(&guest)?;
            send_to_guest(&guest, TEXT_FROM_HOST)?;
            wait_for_guest_clipboard(&guest, TEXT_FROM_HOST)
        });
        Ok(())
    })
}
