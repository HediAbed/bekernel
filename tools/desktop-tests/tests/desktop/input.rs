use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use vm_host::{ExecOptions, Guest, InputCommand};

use crate::support::failure::{Failure, Outcome, ensure_eq};
use crate::support::machine::{DESKTOP_DISPLAY, DesktopOptions, ROOT_USER, boot_desktop};
use crate::support::suite::run_suite;

const KEYBOARD_NODE: &str = "/dev/input/event0";
const MOUSE_NODE: &str = "/dev/input/event1";
const TABLET_NODE: &str = "/dev/input/event2";
const EVENT_BYTES: usize = 24;
const TYPE_AT: usize = 16;
const CODE_AT: usize = 18;
const VALUE_AT: usize = 20;
const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const EV_ABS: u16 = 3;
const SYN_REPORT: u16 = 0;
const KEY_A: u32 = 30;
const REL_X: u16 = 0;
const REL_Y: u16 = 1;
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;
const ABS_LEFT: i32 = 8192;
const ABS_RIGHT: i32 = 24576;
const LEFT_FRACTION: f64 = 0.25;
const RIGHT_FRACTION: f64 = 0.75;
const MOUSE_DX: i32 = 5;
const MOUSE_DY: i32 = -3;
const SEND_INTERVAL: Duration = Duration::from_millis(500);
const KEY_PRESSED: i32 = 1;
const KEY_RELEASED: i32 = 0;
const KEYBOARD_EVENTS: usize = 4;
const MOUSE_EVENTS: usize = 6;
const EVENTS_PER_TABLET_FRAME: usize = 3;
const TABLET_FRAMES: usize = 4;
const TABLET_EVENTS: usize = TABLET_FRAMES * EVENTS_PER_TABLET_FRAME;
const READ_TIMEOUT: Duration = Duration::from_secs(60);

type Event = (u16, u16, i32);

fn parse_events(dump: &str) -> Outcome<Vec<Event>> {
    let bytes: Vec<u8> = dump
        .split_whitespace()
        .map(|pair| u8::from_str_radix(pair, 16).map_err(|error| Failure(format!("{pair}: {error}"))))
        .collect::<Result<_, _>>()?;
    Ok(bytes
        .as_chunks::<EVENT_BYTES>()
        .0
        .iter()
        .map(|event| {
            let half = |at: usize| u16::from_le_bytes([event[at], event[at + 1]]);
            let value = i32::from_le_bytes([
                event[VALUE_AT],
                event[VALUE_AT + 1],
                event[VALUE_AT + 2],
                event[VALUE_AT + 3],
            ]);
            (half(TYPE_AT), half(CODE_AT), value)
        })
        .collect())
}

fn read_events(
    guest: &Guest,
    node: &str,
    count: usize,
    inject: &(dyn Fn(&Guest) + Sync),
) -> Outcome<Vec<Event>> {
    let script = format!("od -An -v -tx1 -w{EVENT_BYTES} -N{} {node}", count * EVENT_BYTES);
    let finished = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            while !finished.load(Ordering::SeqCst) {
                inject(guest);
                thread::sleep(SEND_INTERVAL);
            }
        });
        let result =
            guest.exec("/bin/sh", &["-c", &script], &ExecOptions::as_user(ROOT_USER).within(READ_TIMEOUT));
        finished.store(true, Ordering::SeqCst);
        let result = result?;
        parse_events(&result.stdout)
    })
}

fn shape(events: &[Event]) -> Vec<(u16, u16)> {
    events.iter().map(|(kind, code, _)| (*kind, *code)).collect()
}

fn keyboard_events_reach_the_guest(guest: &Guest) -> Outcome {
    let events = read_events(guest, KEYBOARD_NODE, KEYBOARD_EVENTS, &|guest| {
        let _ = guest.input(InputCommand::Key { code: KEY_A, down: true });
        let _ = guest.input(InputCommand::Key { code: KEY_A, down: false });
    })?;
    let key = u16::try_from(KEY_A)?;
    ensure_eq(
        &shape(&events),
        &vec![(EV_KEY, key), (EV_SYN, SYN_REPORT), (EV_KEY, key), (EV_SYN, SYN_REPORT)],
        || "the keyboard events".to_owned(),
    )?;
    let (first, second) = (events[0].2, events[2].2);
    ensure_eq(&(first.min(second), first.max(second)), &(KEY_RELEASED, KEY_PRESSED), || {
        format!("the keyboard did not get a press and a release, only {first} and {second}")
    })?;
    ensure_eq(&(events[1].2, events[3].2), &(0, 0), || "the keyboard report values".to_owned())
}

fn mouse_movement_reaches_the_guest(guest: &Guest) -> Outcome {
    let events = read_events(guest, MOUSE_NODE, MOUSE_EVENTS, &|guest| {
        let _ = guest.input(InputCommand::MoveBy { dx: MOUSE_DX, dy: MOUSE_DY });
    })?;
    let frame = [(EV_REL, REL_X, MOUSE_DX), (EV_REL, REL_Y, MOUSE_DY), (EV_SYN, SYN_REPORT, 0)];
    ensure_eq(&events, &frame.iter().cycle().take(MOUSE_EVENTS).copied().collect::<Vec<_>>(), || {
        "the mouse events".to_owned()
    })
}

fn tablet_position_reaches_the_guest(guest: &Guest) -> Outcome {
    let events = read_events(guest, TABLET_NODE, TABLET_EVENTS, &|guest| {
        let _ = guest.input(InputCommand::MoveTo { x: LEFT_FRACTION, y: LEFT_FRACTION });
        let _ = guest.input(InputCommand::MoveTo { x: RIGHT_FRACTION, y: RIGHT_FRACTION });
    })?;
    let kinds = vec![(EV_ABS, ABS_X), (EV_ABS, ABS_Y), (EV_SYN, SYN_REPORT)];
    let mut positions = Vec::new();
    for frame in events.as_chunks::<EVENTS_PER_TABLET_FRAME>().0 {
        ensure_eq(&shape(frame), &kinds, || "the kinds of the tablet events".to_owned())?;
        ensure_eq(&frame[0].2, &frame[1].2, || {
            format!("the tablet moved to x {} and y {}", frame[0].2, frame[1].2)
        })?;
        positions.push(frame[0].2);
    }
    let alternating = positions.windows(2).all(|pair| pair[0] != pair[1]);
    let known = positions.iter().all(|position| [ABS_LEFT, ABS_RIGHT].contains(position));
    ensure_eq(&(alternating, known), &(true, true), || format!("the tablet positions {positions:?}"))
}

#[test]
#[ignore = "boots the desktop image, cargo xtask desktop-tests runs it"]
fn run() -> Result<(), String> {
    run_suite("input", |steps| {
        let guest = boot_desktop(&steps.stops(), DESKTOP_DISPLAY, DesktopOptions::default(), None)?;
        steps.step("delivers a key pressed on the host to the guest keyboard", || {
            keyboard_events_reach_the_guest(&guest)
        });
        steps.step("delivers a mouse movement from the host to the guest mouse", || {
            mouse_movement_reaches_the_guest(&guest)
        });
        steps.step("delivers a tablet position from the host to the guest tablet", || {
            tablet_position_reaches_the_guest(&guest)
        });
        Ok(())
    })
}
