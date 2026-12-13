use std::time::Duration;

use crate::error::Outcome;
use crate::screen::{Area, POLL, Point, change_after, click, unchanged_since};
use crate::tab::Tab;

const CLOSE_BUTTON: Point = Point::new(988, 133);
const WELCOME_AREA: Area = Area::new(362, 122, 640, 505);
const CLOSE_DEADLINE: Duration = Duration::from_secs(60);
const QUIET_WINDOW: Duration = Duration::from_millis(300);
const QUIET_DEADLINE: Duration = Duration::from_secs(30);

pub fn close_welcome(tab: &Tab) -> Outcome<()> {
    change_after(
        tab,
        WELCOME_AREA,
        || click(tab, CLOSE_BUTTON),
        CLOSE_DEADLINE,
        POLL,
        "the welcome file never closed",
    )?;
    unchanged_since(
        tab,
        WELCOME_AREA,
        QUIET_WINDOW,
        QUIET_DEADLINE,
        "the desktop kept drawing after the welcome file closed",
        POLL,
    )
    .map(drop)
}
