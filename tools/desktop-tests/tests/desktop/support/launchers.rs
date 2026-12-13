use std::time::Duration;

use vm_host::Guest;

use super::failure::Outcome;
use super::interaction::{run_in_session, time_until_window};
use super::session::{run_as_user_checked, window_list};

const PANEL_LAUNCHER_FILES: &str = "$HOME/.config/xfce4/panel/launcher-*/*.desktop";
const WINDOW_TIMEOUT: Duration = Duration::from_secs(60);
const CLICKS: usize = 2;
const FIRST_CLICK: usize = 1;

#[derive(Debug, Clone, Copy)]
pub struct Launcher {
    pub name: &'static str,
    pub source: &'static str,
    pub app_id: &'static str,
}

pub const TERMINAL_LAUNCHER: Launcher =
    Launcher { name: "the terminal", source: "xfce4-terminal-emulator.desktop", app_id: "xfce4-terminal" };
pub const FILE_MANAGER_LAUNCHER: Launcher =
    Launcher { name: "the file manager", source: "thunar.desktop", app_id: "Thunar" };

fn panel_launcher_file(guest: &Guest, launcher: Launcher) -> Outcome<String> {
    let found = run_as_user_checked(
        guest,
        &format!("grep -l '^X-XFCE-Source=.*/{}$' {PANEL_LAUNCHER_FILES}", launcher.source),
    )?;
    Ok(found.trim().to_owned())
}

pub fn window_count(guest: &Guest, app_id: &str) -> Outcome<usize> {
    let prefix = format!("{app_id}: ");
    Ok(window_list(guest)?.lines().filter(|line| line.starts_with(&prefix)).count())
}

pub fn assert_each_click_opens_another_window(guest: &Guest, launcher: Launcher) -> Outcome {
    let file = panel_launcher_file(guest, launcher)?;
    let before = window_count(guest, launcher.app_id)?;
    for click in FIRST_CLICK..=CLICKS {
        run_in_session(
            guest,
            &format!("cd \"$HOME\" && setsid -f gio launch {file} >/dev/null 2>&1 </dev/null"),
        )?;
        time_until_window(WINDOW_TIMEOUT, &format!("{} window of click {click}", launcher.name), || {
            Ok(window_count(guest, launcher.app_id)? >= before + click)
        })?;
    }
    Ok(())
}
