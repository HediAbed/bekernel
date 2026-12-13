use std::collections::HashSet;
use std::thread;
use std::time::{Duration, Instant};

use crate::error::{BrowserError, Outcome};
use crate::keyboard::{Act, backspace, enter, letter_a, tap, type_text};
use crate::screen::{
    Area, Color, POLL, Point, Samples, change_after, click, color_count, distinct_hashes, hash_of, millis,
    observe_hashes, time_until, unchanged_since,
};
use crate::statistics::median;
use crate::tab::Tab;

const TERMINAL_LAUNCHER: Point = Point::new(585, 745);
const TERMINAL_AREA: Area = Area::new(300, 180, 700, 400);
const TERMINAL_FOCUS: Point = Point::new(680, 400);
pub const SHELL_AREA: Area = Area::new(280, 175, 790, 450);
const TERMINAL_DEADLINE: Duration = Duration::from_secs(60);
const QUIET_WINDOW: Duration = Duration::from_millis(300);
const QUIET_DEADLINE: Duration = Duration::from_secs(30);
const TERMINAL_BACKGROUND: Color = [0, 0, 0];
const TERMINAL_COVERAGE: f64 = 0.9;
const CURSOR_BLINK_WINDOW: Duration = Duration::from_millis(1300);
const KEY_PRESSES: usize = 10;
const KEY_DEADLINE: Duration = Duration::from_secs(5);
const KEY_POLL: Duration = Duration::from_millis(5);
const MARKER_COLOR: Color = [255, 0, 255];
const STARTED_COLOR: Color = [0, 255, 255];
const START_DEADLINE: Duration = Duration::from_secs(240);
const START_POLL: Duration = Duration::from_millis(100);
const WINDOW_POLL_SECONDS: u32 = 1;
const MARKER_WIDTH: u32 = 40;
const MARKER_PIXELS: f64 = 2000.0;
const COMPUTE_SEQUENCE_END: u32 = 1_000_000;
pub const COMPUTE_DEADLINE: Duration = Duration::from_secs(120);
const COMPUTE_POLL: Duration = Duration::from_millis(10);

pub fn marker_command(color: Color) -> String {
    let [red, green, blue] = color;
    format!(r"printf '\033[48;2;{red};{green};{blue}m%{MARKER_WIDTH}s\033[0m\n' ''")
}

pub fn marker_shown(tab: &Tab, color: Color) -> Outcome<bool> {
    Ok(color_count(tab, SHELL_AREA, color)? >= MARKER_PIXELS)
}

fn quiet(tab: &Tab, failure: &str) -> Outcome<()> {
    unchanged_since(tab, SHELL_AREA, QUIET_WINDOW, QUIET_DEADLINE, failure, POLL).map(drop)
}

fn quiet_terminal(tab: &Tab, failure: &str) -> Outcome<()> {
    unchanged_since(tab, TERMINAL_AREA, QUIET_WINDOW, QUIET_DEADLINE, failure, POLL).map(drop)
}

fn covers_area(background_pixels: f64) -> bool {
    background_pixels >= f64::from(TERMINAL_AREA.pixels()) * TERMINAL_COVERAGE
}

fn terminal_drawn(tab: &Tab) -> Outcome<bool> {
    Ok(covers_area(color_count(tab, TERMINAL_AREA, TERMINAL_BACKGROUND)?))
}

pub fn open_terminal(tab: &Tab) -> Outcome<u64> {
    let opened = time_until(
        || click(tab, TERMINAL_LAUNCHER),
        || terminal_drawn(tab),
        TERMINAL_DEADLINE,
        POLL,
        "the terminal never opened",
    )?;
    quiet_terminal(tab, "the terminal never stopped drawing")?;
    click(tab, TERMINAL_FOCUS)?;
    quiet_terminal(tab, "the terminal never settled after taking the keyboard")?;
    Ok(opened)
}

pub fn focus_terminal(tab: &Tab) -> Outcome<()> {
    click(tab, TERMINAL_FOCUS)?;
    quiet(tab, "the terminal never settled after taking the keyboard")
}

fn start_command(command: &str, app_id: &str) -> String {
    let window = format!("app_id:{app_id}");
    format!(
        "{command} &until wlrctl toplevel find {window};do sleep {WINDOW_POLL_SECONDS};done;wlrctl toplevel minimize {window};{}",
        marker_command(STARTED_COLOR)
    )
}

pub fn start_minimized(tab: &Tab, command: &str, app_id: &str) -> Outcome<()> {
    type_command(tab, &start_command(command, app_id))?;
    time_until(
        || tap(tab, &enter()),
        || marker_shown(tab, STARTED_COLOR),
        START_DEADLINE,
        START_POLL,
        &format!("{app_id} never started"),
    )
    .map(drop)
}

fn first_appearance(samples: &[(Instant, u64)], hashes: &HashSet<u64>) -> Option<Instant> {
    samples.iter().find(|(_, hash)| hashes.contains(hash)).map(|(at, _)| *at)
}

fn confirmed_echo(tab: &Tab, known: &HashSet<u64>, started: Instant) -> Outcome<(u64, HashSet<u64>)> {
    let deadline = started + KEY_DEADLINE;
    let mut since_tap: Samples = Vec::new();
    while Instant::now() < deadline {
        let hash = hash_of(tab, TERMINAL_AREA)?;
        since_tap.push((Instant::now(), hash));
        if known.contains(&hash) {
            thread::sleep(KEY_POLL);
            continue;
        }
        let window = observe_hashes(tab, TERMINAL_AREA, CURSOR_BLINK_WINDOW, KEY_POLL)?;
        let current = distinct_hashes(&window);
        since_tap.extend(window);
        if current.is_disjoint(known) {
            let appeared = first_appearance(&since_tap, &current).unwrap_or(started);
            return Ok((millis(appeared.duration_since(started)), current));
        }
    }
    let appeared = since_tap.iter().any(|(_, hash)| !known.contains(hash));
    let failure =
        if appeared { "a key left no mark on the screen" } else { "a key never reached the screen" };
    Err(BrowserError::scenario(failure))
}

pub fn key_to_screen(tab: &Tab) -> Outcome<u64> {
    let key = letter_a();
    let mut known = distinct_hashes(&observe_hashes(tab, TERMINAL_AREA, CURSOR_BLINK_WINDOW, KEY_POLL)?);
    let mut waits = Vec::with_capacity(KEY_PRESSES);
    for _ in 0..KEY_PRESSES {
        let started = Instant::now();
        tap(tab, &key)?;
        let (wait, current) = confirmed_echo(tab, &known, started)?;
        waits.push(wait);
        known = current;
    }
    median(&waits).ok_or_else(|| BrowserError::scenario("no key press was measured"))
}

pub fn erase_typed_keys(tab: &Tab) -> Outcome<()> {
    let key = backspace();
    for _ in 0..KEY_PRESSES {
        change_after(
            tab,
            SHELL_AREA,
            || tap(tab, &key),
            KEY_DEADLINE,
            KEY_POLL,
            "an erased character never left the screen",
        )?;
    }
    Ok(())
}

pub fn type_command(tab: &Tab, command: &str) -> Outcome<()> {
    let mut echoed = |act: Act<'_>| {
        change_after(
            tab,
            SHELL_AREA,
            act,
            KEY_DEADLINE,
            KEY_POLL,
            "a typed character never reached the screen",
        )
        .map(drop)
    };
    type_text(tab, command, &mut echoed)?;
    quiet(tab, "the terminal kept drawing while the command was typed")
}

pub fn run_command(tab: &Tab, command: &str) -> Outcome<()> {
    type_command(tab, command)?;
    tap(tab, &enter())?;
    quiet(tab, "the terminal kept drawing after the command ran")
}

fn type_command_without_markers(tab: &Tab, command: &str, colors: &[Color]) -> Outcome<()> {
    type_command(tab, command)?;
    for color in colors {
        if color_count(tab, SHELL_AREA, *color)? > 0.0 {
            return Err(BrowserError::scenario(
                "a completion marker was on the screen before the command ran",
            ));
        }
    }
    Ok(())
}

pub fn command_to_marker(tab: &Tab, command: &str, deadline: Duration) -> Outcome<u64> {
    let marked = format!("{command};{}", marker_command(MARKER_COLOR));
    type_command_without_markers(tab, &marked, &[MARKER_COLOR])?;
    time_until(
        || tap(tab, &enter()),
        || marker_shown(tab, MARKER_COLOR),
        deadline,
        COMPUTE_POLL,
        "the command never reached its completion marker",
    )
}

pub fn compute_to_marker(tab: &Tab) -> Outcome<u64> {
    let command = format!("seq 1 {COMPUTE_SEQUENCE_END}|gzip -9|sha256sum>/dev/null");
    command_to_marker(tab, &command, COMPUTE_DEADLINE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_command_paints_forty_cells_in_the_given_background_colour() {
        assert_eq!(marker_command([255, 0, 255]), r"printf '\033[48;2;255;0;255m%40s\033[0m\n' ''");
    }

    #[test]
    fn a_terminal_is_drawn_when_its_background_covers_nine_tenths_of_the_area() {
        let area = f64::from(TERMINAL_AREA.pixels());
        assert!(covers_area(area * 0.95));
        assert!(covers_area(area * TERMINAL_COVERAGE));
        assert!(!covers_area(area * 0.5));
        assert!(!covers_area(0.0));
    }

    #[test]
    fn the_echo_is_dated_by_the_first_sight_of_the_state_that_stayed_not_by_a_flicker_before_it() {
        let origin = Instant::now();
        let at = |ms: u64| origin + Duration::from_millis(ms);
        let samples = [(at(5), 73), (at(10), 92), (at(30), 44), (at(35), 44)];
        let settled: HashSet<u64> = HashSet::from([44]);
        assert_eq!(first_appearance(&samples, &settled), Some(at(30)));
        assert_eq!(first_appearance(&samples, &HashSet::from([1])), None);
        assert_eq!(distinct_hashes(&samples).len(), 3);
    }

    #[test]
    fn a_started_program_is_minimized_once_its_window_exists_and_then_announced() {
        let command = start_command("codium /tmp/a.txt", "com.visualstudio.CodeOSS");
        assert!(
            command.starts_with(
                "codium /tmp/a.txt &until wlrctl toplevel find app_id:com.visualstudio.CodeOSS;"
            )
        );
        assert!(
            command.contains("do sleep 1;done;wlrctl toplevel minimize app_id:com.visualstudio.CodeOSS;")
        );
        assert!(command.ends_with(&marker_command(STARTED_COLOR)));
    }
}
