use std::collections::HashSet;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::error::{BrowserError, Outcome};
use crate::tab::Tab;

const DESKTOP_SHOWN: &str = include_str!("../../../tests/browser/page/desktop-shown.js");
const AREA_HASH: &str = include_str!("../../../tests/browser/page/area-hash.js");
const PIXELS_EQUAL_TO: &str = include_str!("../../../tests/browser/page/pixels-equal-to.js");
const PIXELS_BRIGHTER_THAN: &str = include_str!("../../../tests/browser/page/pixels-brighter-than.js");
const FNV_OFFSET: u32 = 2_166_136_261;
const FNV_PRIME: u32 = 16_777_619;
const HALF: u32 = 2;
const UNSIZED_CANVAS_WIDTH: u32 = 300;
const PIXEL_CHANNELS: u32 = 4;
const COLOR_CHANNEL_COUNT: usize = 3;
const PRIMARY_BUTTON: &str = "left";
const WHEEL_POINTER: &str = "mouse";
const ROUNDING: Duration = Duration::from_micros(500);
pub const POLL: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy)]
pub struct Area {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Area {
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self { x, y, width, height }
    }

    pub const fn pixels(self) -> u32 {
        self.width * self.height
    }

    fn json(self) -> Value {
        json!({ "x": self.x, "y": self.y, "width": self.width, "height": self.height })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Point {
    pub x: u32,
    pub y: u32,
}

impl Point {
    pub const fn new(x: u32, y: u32) -> Self {
        Self { x, y }
    }
}

pub type Color = [u8; COLOR_CHANNEL_COUNT];

pub fn millis(duration: Duration) -> u64 {
    u64::try_from((duration + ROUNDING).as_millis()).unwrap_or(u64::MAX)
}

pub fn since(started: Instant) -> u64 {
    millis(started.elapsed())
}

pub fn in_page(probe: &str, arguments: &[Value]) -> String {
    let arguments: Vec<String> = arguments.iter().map(Value::to_string).collect();
    format!("({probe})({})", arguments.join(", "))
}

fn number(value: &Value) -> Outcome<f64> {
    value
        .as_f64()
        .ok_or_else(|| BrowserError::Protocol(format!("the page returned {value} instead of a number")))
}

pub fn desktop_is_shown(tab: &Tab) -> Outcome<bool> {
    let shown = tab.evaluate(&in_page(DESKTOP_SHOWN, &[json!(UNSIZED_CANVAS_WIDTH), json!(HALF)]))?;
    Ok(shown.as_bool().unwrap_or(false))
}

pub fn hash_of(tab: &Tab, area: Area) -> Outcome<u64> {
    let hash = tab.evaluate(&in_page(AREA_HASH, &[area.json(), json!(FNV_OFFSET), json!(FNV_PRIME)]))?;
    Ok(number(&hash)?.to_bits())
}

pub fn color_count(tab: &Tab, area: Area, color: Color) -> Outcome<f64> {
    let count =
        tab.evaluate(&in_page(PIXELS_EQUAL_TO, &[area.json(), json!(color), json!(PIXEL_CHANNELS)]))?;
    number(&count)
}

pub fn bright_count(tab: &Tab, area: Area, level: u32) -> Outcome<f64> {
    let arguments = [area.json(), json!(level), json!(PIXEL_CHANNELS), json!(COLOR_CHANNEL_COUNT)];
    number(&tab.evaluate(&in_page(PIXELS_BRIGHTER_THAN, &arguments))?)
}

pub type Samples = Vec<(Instant, u64)>;

pub fn observe_hashes(tab: &Tab, area: Area, window: Duration, poll: Duration) -> Outcome<Samples> {
    let end = Instant::now() + window;
    let mut samples = Vec::new();
    while Instant::now() < end {
        samples.push((Instant::now(), hash_of(tab, area)?));
        thread::sleep(poll);
    }
    Ok(samples)
}

pub fn distinct_hashes(samples: &[(Instant, u64)]) -> HashSet<u64> {
    samples.iter().map(|(_, hash)| *hash).collect()
}

pub fn until(
    mut holds: impl FnMut() -> Outcome<bool>,
    deadline: Duration,
    poll: Duration,
    failure: &str,
) -> Outcome<()> {
    let end = Instant::now() + deadline;
    while Instant::now() < end {
        if holds()? {
            return Ok(());
        }
        thread::sleep(poll);
    }
    Err(BrowserError::scenario(failure))
}

pub fn unchanged_since(
    tab: &Tab,
    area: Area,
    window: Duration,
    deadline: Duration,
    failure: &str,
    poll: Duration,
) -> Outcome<Instant> {
    let mut last = hash_of(tab, area)?;
    let mut stable_since = Instant::now();
    until(
        || {
            let now = hash_of(tab, area)?;
            if now != last {
                stable_since = Instant::now();
            }
            last = now;
            Ok(stable_since.elapsed() >= window)
        },
        deadline,
        poll,
        failure,
    )?;
    Ok(stable_since)
}

pub fn change_after(
    tab: &Tab,
    area: Area,
    act: impl FnOnce() -> Outcome<()>,
    deadline: Duration,
    poll: Duration,
    failure: &str,
) -> Outcome<u64> {
    let before = hash_of(tab, area)?;
    let started = Instant::now();
    act()?;
    until(|| Ok(hash_of(tab, area)? != before), deadline, poll, failure)?;
    Ok(since(started))
}

pub fn time_until(
    act: impl FnOnce() -> Outcome<()>,
    holds: impl FnMut() -> Outcome<bool>,
    deadline: Duration,
    poll: Duration,
    failure: &str,
) -> Outcome<u64> {
    let started = Instant::now();
    act()?;
    until(holds, deadline, poll, failure)?;
    Ok(since(started))
}

pub fn click(tab: &Tab, point: Point) -> Outcome<()> {
    let at = json!({ "x": point.x, "y": point.y, "button": PRIMARY_BUTTON, "clickCount": 1 });
    let moved = json!({ "type": "mouseMoved", "x": point.x, "y": point.y });
    tab.send("Input.dispatchMouseEvent", moved)?;
    tab.send("Input.dispatchMouseEvent", with_type(&at, "mousePressed"))?;
    tab.send("Input.dispatchMouseEvent", with_type(&at, "mouseReleased")).map(drop)
}

fn with_type(event: &Value, kind: &str) -> Value {
    let mut typed = event.clone();
    typed["type"] = json!(kind);
    typed
}

pub fn wheel(tab: &Tab, point: Point, delta_y: u32) -> Outcome<()> {
    let event = json!({
        "type": "mouseWheel",
        "x": point.x,
        "y": point.y,
        "deltaX": 0,
        "deltaY": delta_y,
        "pointerType": WHEEL_POINTER,
    });
    tab.send("Input.dispatchMouseEvent", event).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_probe_is_called_with_its_arguments_as_json() {
        let call = in_page("function probe(a, b) { return a; }", &[json!({ "x": 1 }), json!([2, 3])]);
        assert_eq!(call, "(function probe(a, b) { return a; })({\"x\":1}, [2,3])");
    }

    #[test]
    fn durations_are_rounded_to_whole_milliseconds() {
        assert_eq!(millis(Duration::from_micros(1499)), 1);
        assert_eq!(millis(Duration::from_micros(1500)), 2);
    }

    #[test]
    fn an_area_has_as_many_pixels_as_width_times_height() {
        assert_eq!(Area::new(0, 0, 640, 505).pixels(), 323_200);
    }

    #[test]
    fn a_wait_that_never_holds_fails_with_its_own_message() {
        let error = until(|| Ok(false), Duration::from_millis(30), Duration::from_millis(5), "it never held")
            .unwrap_err();
        assert_eq!(error.to_string(), "it never held");
    }

    #[test]
    fn a_wait_ends_as_soon_as_its_condition_holds() {
        let mut polls = 0;
        until(
            || {
                polls += 1;
                Ok(polls == 3)
            },
            Duration::from_secs(5),
            Duration::from_millis(1),
            "never",
        )
        .unwrap();
        assert_eq!(polls, 3);
    }
}
