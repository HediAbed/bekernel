use std::thread;
use std::time::{Duration, Instant};

use crate::error::{BrowserError, Outcome};
use crate::guest_files::{EDITOR_FILE, START_TEXT_FILE};
use crate::keyboard::{Act, enter, tap, type_text};
use crate::screen::{
    Area, Color, Point, bright_count, change_after, click, color_count, hash_of, millis, time_until,
    unchanged_since, wheel,
};
use crate::tab::Tab;
use crate::terminal::{start_minimized, type_command};

const EDITOR_APP_ID: &str = "com.visualstudio.CodeOSS";
const MINIMIZE_BUTTON: Point = Point::new(1201, 46);
const MINIMIZE_DEADLINE: Duration = Duration::from_secs(30);
const MINIMIZE_POLL: Duration = Duration::from_millis(100);
const EDITOR_BACKGROUND: Color = [18, 19, 20];
const BACKGROUND_AREA: Area = Area::new(600, 130, 500, 550);
const BACKGROUND_SHARE: f64 = 0.9;
const TEXT_COLUMN_AREA: Area = Area::new(205, 120, 125, 570);
const TEXT_LEVEL: u32 = 150;
const TEXT_PIXELS: f64 = 1500.0;
const TEXT_VIEW: Area = Area::new(205, 120, 940, 575);
const TYPED_ROW: Area = Area::new(205, 388, 440, 19);
const TYPED_ROW_PIXELS: f64 = 475.0;
const CARET_POINT: Point = Point::new(700, 400);
const OPEN_DEADLINE: Duration = Duration::from_secs(120);
const OPEN_POLL: Duration = Duration::from_millis(20);
const STILL_WINDOW: Duration = Duration::from_secs(1);
const STILL_DEADLINE: Duration = Duration::from_secs(60);
const CHANGE_POLL: Duration = Duration::from_millis(10);
const LAST_CHANGE_WINDOW: Duration = Duration::from_millis(400);
const LAST_CHANGE_DEADLINE: Duration = Duration::from_secs(60);
const TYPED_LINE: &str = "thequickbrownfoxjumps";
const ECHO_DEADLINE: Duration = Duration::from_secs(10);
const ECHO_REST: Duration = Duration::from_millis(100);
const SCROLL_STEPS: u32 = 10;
const SCROLL_STEP_PIXELS: u32 = 100;
const SCROLL_PACE: Duration = Duration::from_millis(30);

fn editor_shown(tab: &Tab) -> Outcome<bool> {
    let background = color_count(tab, BACKGROUND_AREA, EDITOR_BACKGROUND)?;
    if background < f64::from(BACKGROUND_AREA.pixels()) * BACKGROUND_SHARE {
        return Ok(false);
    }
    Ok(bright_count(tab, TEXT_COLUMN_AREA, TEXT_LEVEL)? >= TEXT_PIXELS)
}

pub fn start_editor(tab: &Tab) -> Outcome<()> {
    start_minimized(tab, &format!("codium {START_TEXT_FILE}"), EDITOR_APP_ID)
}

pub fn minimize_editor(tab: &Tab) -> Outcome<()> {
    change_after(
        tab,
        TEXT_VIEW,
        || click(tab, MINIMIZE_BUTTON),
        MINIMIZE_DEADLINE,
        MINIMIZE_POLL,
        "the editor never went away",
    )
    .map(drop)
}

pub fn open_editor(tab: &Tab) -> Outcome<u64> {
    type_command(tab, &format!("codium {EDITOR_FILE};wlrctl toplevel focus app_id:{EDITOR_APP_ID}"))?;
    time_until(
        || tap(tab, &enter()),
        || editor_shown(tab),
        OPEN_DEADLINE,
        OPEN_POLL,
        "the editor never showed the file",
    )
}

pub fn focus_editor_text(tab: &Tab) -> Outcome<()> {
    click(tab, CARET_POINT)?;
    unchanged_since(
        tab,
        TEXT_VIEW,
        STILL_WINDOW,
        STILL_DEADLINE,
        "the editor never stopped redrawing",
        crate::screen::POLL,
    )
    .map(drop)
}

fn last_change_after(tab: &Tab, started_at: Instant, failure: &str) -> Outcome<u64> {
    let stable_since =
        unchanged_since(tab, TEXT_VIEW, LAST_CHANGE_WINDOW, LAST_CHANGE_DEADLINE, failure, CHANGE_POLL)?;
    if stable_since < started_at {
        return Err(BrowserError::scenario(failure));
    }
    Ok(millis(stable_since.duration_since(started_at)))
}

pub fn type_in_editor(tab: &Tab) -> Outcome<u64> {
    let before = hash_of(tab, TEXT_VIEW)?;
    let mut total_ms = 0;
    let mut echoed = |act: Act<'_>| -> Outcome<()> {
        total_ms += change_after(
            tab,
            TEXT_VIEW,
            act,
            ECHO_DEADLINE,
            CHANGE_POLL,
            "a typed character never reached the editor",
        )?;
        unchanged_since(
            tab,
            TEXT_VIEW,
            ECHO_REST,
            STILL_DEADLINE,
            "the editor kept drawing between keys",
            CHANGE_POLL,
        )
        .map(drop)
    };
    type_text(tab, TYPED_LINE, &mut echoed)?;
    unchanged_since(
        tab,
        TEXT_VIEW,
        LAST_CHANGE_WINDOW,
        LAST_CHANGE_DEADLINE,
        "the editor kept drawing after the last key",
        CHANGE_POLL,
    )?;
    if hash_of(tab, TEXT_VIEW)? == before {
        return Err(BrowserError::scenario("typing left no mark on the editor"));
    }
    let typed_pixels = bright_count(tab, TYPED_ROW, TEXT_LEVEL)?;
    if typed_pixels < TYPED_ROW_PIXELS {
        return Err(BrowserError::scenario(format!(
            "the typed line is not on the screen ({typed_pixels} text pixels)"
        )));
    }
    Ok(total_ms)
}

pub fn scroll_editor(tab: &Tab) -> Outcome<u64> {
    let before = hash_of(tab, TEXT_VIEW)?;
    let started = Instant::now();
    for _ in 0..SCROLL_STEPS {
        wheel(tab, CARET_POINT, SCROLL_STEP_PIXELS)?;
        thread::sleep(SCROLL_PACE);
    }
    let elapsed = last_change_after(tab, started, "scrolling never changed the editor")?;
    if hash_of(tab, TEXT_VIEW)? == before {
        return Err(BrowserError::scenario("scrolling left the editor as it was"));
    }
    Ok(elapsed)
}
