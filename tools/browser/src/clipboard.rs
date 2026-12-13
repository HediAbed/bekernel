use std::time::Duration;

use serde_json::json;

use crate::error::{BrowserError, Outcome};
use crate::keyboard::{enter, press_paste_chord, tap};
use crate::screen::{Color, POLL, change_after, time_until};
use crate::tab::Tab;
use crate::terminal::{SHELL_AREA, marker_command, marker_shown, type_command};

const COPIED_TEXT: &str = "copied in the desktop";
const PASTED_COLOR: Color = [0, 0, 255];
const READ_ON_FOCUS_COLOR: Color = [0, 255, 0];
const RUN_CLIPBOARD_COMMAND: &str = r#"eval "$(wl-paste)""#;
const FOCUS_EVENT: &str = "focus";
const CLIPBOARD_DEADLINE: Duration = Duration::from_secs(30);
const CLIPBOARD_POLL: Duration = Duration::from_millis(50);
const MARKER_DEADLINE: Duration = Duration::from_secs(60);
const MARKER_POLL: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy)]
pub struct ClipboardTimes {
    pub copy_to_page_ms: u64,
    pub paste_to_desktop_ms: u64,
}

fn copy_command() -> String {
    format!("printf %s '{COPIED_TEXT}'|wl-copy")
}

fn page_clipboard(tab: &Tab) -> Outcome<Option<String>> {
    match tab.evaluate("navigator.clipboard.readText()") {
        Ok(value) => Ok(value.as_str().map(str::to_owned)),
        Err(BrowserError::Evaluate(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

fn set_page_clipboard(tab: &Tab, text: &str) -> Outcome<()> {
    tab.evaluate(&format!("navigator.clipboard.writeText({})", json!(text))).map(drop)
}

fn press_enter_until_marker(tab: &Tab, color: Color, failure: &str) -> Outcome<()> {
    time_until(|| tap(tab, &enter()), || marker_shown(tab, color), MARKER_DEADLINE, MARKER_POLL, failure)
        .map(drop)
}

fn copy_from_desktop(tab: &Tab) -> Outcome<u64> {
    type_command(tab, &copy_command())?;
    time_until(
        || tap(tab, &enter()),
        || Ok(page_clipboard(tab)?.as_deref() == Some(COPIED_TEXT)),
        CLIPBOARD_DEADLINE,
        CLIPBOARD_POLL,
        "the text copied in the desktop never reached the clipboard of the page",
    )
}

fn paste_with_paste_key(tab: &Tab) -> Outcome<u64> {
    set_page_clipboard(tab, &marker_command(PASTED_COLOR))?;
    let shown = change_after(
        tab,
        SHELL_AREA,
        || press_paste_chord(tab),
        CLIPBOARD_DEADLINE,
        POLL,
        "the text pasted with the paste key never reached the screen",
    )?;
    press_enter_until_marker(tab, PASTED_COLOR, "the pasted command never ran as pasted")?;
    Ok(shown)
}

fn read_clipboard_on_focus(tab: &Tab) -> Outcome<()> {
    set_page_clipboard(tab, &marker_command(READ_ON_FOCUS_COLOR))?;
    tab.evaluate(&format!("window.dispatchEvent(new Event({}))", json!(FOCUS_EVENT)))?;
    type_command(tab, RUN_CLIPBOARD_COMMAND)?;
    press_enter_until_marker(
        tab,
        READ_ON_FOCUS_COLOR,
        "the clipboard read when the page got focus never reached the desktop",
    )
}

pub fn measure_clipboard(tab: &Tab) -> Outcome<ClipboardTimes> {
    let copy_to_page_ms = copy_from_desktop(tab)?;
    let paste_to_desktop_ms = paste_with_paste_key(tab)?;
    read_clipboard_on_focus(tab)?;
    Ok(ClipboardTimes { copy_to_page_ms, paste_to_desktop_ms })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_copies_through_the_wayland_clipboard() {
        assert_eq!(copy_command(), "printf %s 'copied in the desktop'|wl-copy");
    }
}
