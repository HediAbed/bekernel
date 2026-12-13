use std::time::Duration;

use crate::error::Outcome;
use crate::guest_files::{PAGE_COLOR, PAGE_FILE, START_PAGE_FILE};
use crate::keyboard::{enter, tap};
use crate::screen::{Area, color_count, time_until};
use crate::tab::Tab;
use crate::terminal::{start_minimized, type_command};

const BROWSER_APP_ID: &str = "chromium";
const CONTENT_AREA: Area = Area::new(300, 150, 800, 500);
const CONTENT_SHARE: f64 = 0.9;
const OPEN_DEADLINE: Duration = Duration::from_secs(120);
const OPEN_POLL: Duration = Duration::from_millis(20);

fn page_shown(tab: &Tab) -> Outcome<bool> {
    Ok(color_count(tab, CONTENT_AREA, PAGE_COLOR)? >= f64::from(CONTENT_AREA.pixels()) * CONTENT_SHARE)
}

pub fn start_browser(tab: &Tab) -> Outcome<()> {
    start_minimized(tab, &format!("chromium file://{START_PAGE_FILE}"), BROWSER_APP_ID)
}

pub fn open_browser(tab: &Tab) -> Outcome<u64> {
    type_command(tab, &format!("chromium file://{PAGE_FILE};wlrctl toplevel focus app_id:{BROWSER_APP_ID}"))?;
    time_until(
        || tap(tab, &enter()),
        || page_shown(tab),
        OPEN_DEADLINE,
        OPEN_POLL,
        "the browser never showed the page",
    )
}
