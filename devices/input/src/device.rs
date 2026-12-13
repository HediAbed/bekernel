use std::collections::VecDeque;

use device_kit::{GuestFault, Host};

use crate::event::{
    ABS_X, ABS_Y, EV_ABS, EV_KEY, EV_REL, EV_SYN, EVENT_BYTES, Event, REL_WHEEL, REL_X, REL_Y, SYN_REPORT,
};
use crate::pressed::Pressed;
use crate::snapshot::Snapshot;

const MAX_QUEUED: usize = 4096;
const ABS_MAX: f64 = 32767.0;
const ABS_STEPS: f64 = ABS_MAX + 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Pointer {
    Keyboard = 0,
    Mouse = 1,
    Tablet = 2,
}

impl Pointer {
    const ALL: [Self; 3] = [Self::Keyboard, Self::Mouse, Self::Tablet];

    const fn number(self) -> u32 {
        self as u32
    }

    const fn bit(self) -> u32 {
        1 << self.number()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Position {
    x: Option<i32>,
    y: Option<i32>,
}

#[derive(Debug, Clone, Copy)]
struct Change {
    kind: u32,
    code: u32,
    value: i32,
}

#[derive(Debug, Clone, Default)]
pub struct InputDevice {
    enabled: bool,
    probed: bool,
    mask: u32,
    delivered: u64,
    dropped: u64,
    queue: VecDeque<Event>,
    keys: Pressed,
    buttons: Pressed,
    tablet_buttons: Pressed,
    position: Position,
}

fn absolute(fraction: f64) -> Option<i32> {
    let step = (fraction * ABS_STEPS).floor();
    #[expect(clippy::cast_possible_truncation)]
    let placed = step.clamp(0.0, ABS_MAX) as i32;
    (!step.is_nan()).then_some(placed)
}

fn moved(target: Option<i32>, last: Option<i32>) -> bool {
    target.is_none() || target != last
}

impl InputDevice {
    #[must_use]
    pub fn new(enabled: bool) -> Self {
        Self { enabled, ..Self::default() }
    }

    #[must_use]
    pub fn mask(&self) -> u32 {
        self.mask
    }

    #[must_use]
    pub fn probed(&self) -> bool {
        self.probed
    }

    #[must_use]
    pub fn delivered(&self) -> u64 {
        self.delivered
    }

    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    pub fn probe(&mut self) -> bool {
        self.probed = true;
        self.enabled
    }

    fn is_open(&self, pointer: Pointer) -> bool {
        self.mask & pointer.bit() != 0
    }

    fn is_full(&self) -> bool {
        self.queue.len() >= MAX_QUEUED
    }

    fn pressed(&mut self, pointer: Pointer) -> &mut Pressed {
        match pointer {
            Pointer::Keyboard => &mut self.keys,
            Pointer::Mouse => &mut self.buttons,
            Pointer::Tablet => &mut self.tablet_buttons,
        }
    }

    fn drop_event(&mut self) -> bool {
        self.dropped += 1;
        false
    }

    fn send(
        &mut self,
        host: &mut impl Host,
        pointer: Pointer,
        changes: impl IntoIterator<Item = Change>,
    ) -> bool {
        let device = pointer.number();
        let queued = self.queue.len();
        for change in changes {
            self.queue.push_back(Event { device, kind: change.kind, code: change.code, value: change.value });
        }
        if self.queue.len() > queued {
            self.queue.push_back(Event { device, kind: EV_SYN, code: SYN_REPORT, value: 0 });
            host.raise();
        }
        true
    }

    pub fn press(&mut self, host: &mut impl Host, pointer: Pointer, code: u32, down: bool) -> bool {
        if down {
            if !self.is_open(pointer) {
                return self.drop_event();
            }
            if !self.pressed(pointer).insert(code) {
                return true;
            }
        } else if !self.pressed(pointer).remove(code) {
            return false;
        }
        self.send(host, pointer, [Change { kind: EV_KEY, code, value: i32::from(down) }])
    }

    pub fn move_by(&mut self, host: &mut impl Host, dx: i32, dy: i32) -> bool {
        if !self.is_open(Pointer::Mouse) || self.is_full() {
            return self.drop_event();
        }
        let axes = [(REL_X, dx), (REL_Y, dy)];
        let changes = axes.into_iter().filter(|(_, distance)| *distance != 0).map(|(code, value)| Change {
            kind: EV_REL,
            code,
            value,
        });
        self.send(host, Pointer::Mouse, changes)
    }

    pub fn wheel(&mut self, host: &mut impl Host, pointer: Pointer, clicks: i32) -> bool {
        if !self.is_open(pointer) {
            return self.drop_event();
        }
        let turned = (clicks != 0).then_some(Change { kind: EV_REL, code: REL_WHEEL, value: clicks });
        self.send(host, pointer, turned)
    }

    pub fn move_to(&mut self, host: &mut impl Host, x: f64, y: f64) -> bool {
        if !self.is_open(Pointer::Tablet) || self.is_full() {
            return self.drop_event();
        }
        let target = Position { x: absolute(x), y: absolute(y) };
        let axes = [(ABS_X, target.x, self.position.x), (ABS_Y, target.y, self.position.y)];
        let changes = axes
            .into_iter()
            .filter(|(_, target, last)| moved(*target, *last))
            .map(|(code, target, _)| Change { kind: EV_ABS, code, value: target.unwrap_or_default() });
        self.position = target;
        self.send(host, Pointer::Tablet, changes)
    }

    fn release(&mut self, host: &mut impl Host, pointer: Pointer) {
        while let Some(code) = self.pressed(pointer).codes().first().copied() {
            self.press(host, pointer, code, false);
        }
    }

    pub fn release_all(&mut self, host: &mut impl Host) {
        for pointer in Pointer::ALL {
            self.release(host, pointer);
        }
    }

    pub fn set_open(&mut self, host: &mut impl Host, mask: u32) {
        let closed = self.mask & !mask;
        self.mask = mask;
        for pointer in Pointer::ALL.into_iter().filter(|pointer| closed & pointer.bit() != 0) {
            self.release(host, pointer);
        }
        if closed & Pointer::Tablet.bit() != 0 {
            self.position = Position::default();
        }
    }

    pub fn read(&mut self, host: &mut impl Host, address: u64, max: i64) -> Result<u64, GuestFault> {
        let count = usize::try_from(max).unwrap_or(0).min(self.queue.len());
        let mut bytes = Vec::with_capacity(count * EVENT_BYTES);
        for event in self.queue.iter().take(count) {
            event.encode_into(&mut bytes);
        }
        if count > 0 {
            host.write_guest(address, &bytes)?;
        }
        let taken = self.queue.drain(..count).count();
        let delivered = u64::try_from(taken).unwrap_or(u64::MAX);
        self.delivered = self.delivered.saturating_add(delivered);
        Ok(delivered)
    }

    #[must_use]
    pub fn save(&self) -> Snapshot {
        Snapshot {
            mask: self.mask,
            keys: self.keys.codes().to_vec(),
            buttons: self.buttons.codes().to_vec(),
            tablet_buttons: self.tablet_buttons.codes().to_vec(),
            queue: self.queue.iter().copied().collect(),
        }
    }

    pub fn restore(&mut self, host: &mut impl Host, snapshot: &Snapshot) {
        self.probed = true;
        self.mask = snapshot.mask;
        self.queue = snapshot.queue.iter().take(MAX_QUEUED).copied().collect();
        self.keys = Pressed::from_codes(&snapshot.keys);
        self.buttons = Pressed::from_codes(&snapshot.buttons);
        self.tablet_buttons = Pressed::from_codes(&snapshot.tablet_buttons);
        self.position = Position::default();
        self.release_all(host);
        if !self.queue.is_empty() {
            host.raise();
        }
    }
}

#[cfg(test)]
mod tests {
    use device_kit::fake::FakeHost;

    use super::*;

    const KEY_A: u32 = 30;
    const KEY_B: u32 = 48;
    const BTN_LEFT: u32 = 0x110;
    const ALL_OPEN: u32 = 0b111;
    const KEYBOARD_ONLY: u32 = 0b001;
    const MEMORY_BYTES: usize = 256;
    const BUFFER: u64 = 16;
    const ROOM: i64 = 8;

    fn open_device() -> (InputDevice, FakeHost) {
        let mut host = FakeHost::with_memory(MEMORY_BYTES);
        let mut device = InputDevice::new(true);
        device.set_open(&mut host, ALL_OPEN);
        (device, host)
    }

    fn queued(device: &InputDevice) -> Vec<(u32, u32, u32, i32)> {
        device.save().queue.iter().map(|event| (event.device, event.kind, event.code, event.value)).collect()
    }

    #[test]
    fn answers_the_probe_by_whether_it_is_offered() {
        let mut offered = InputDevice::new(true);
        let mut absent = InputDevice::new(false);
        assert!(!offered.probed());
        assert!(offered.probe());
        assert!(offered.probed());
        assert!(!absent.probe());
    }

    #[test]
    fn queues_a_press_with_its_report_and_raises_once() {
        let (mut device, mut host) = open_device();
        assert!(device.press(&mut host, Pointer::Keyboard, KEY_A, true));
        assert_eq!(queued(&device), vec![(0, EV_KEY, KEY_A, 1), (0, EV_SYN, SYN_REPORT, 0)]);
        assert_eq!(host.raised, 1);
    }

    #[test]
    fn ignores_the_repeat_of_a_held_key_and_the_release_of_an_unknown_one() {
        let (mut device, mut host) = open_device();
        device.press(&mut host, Pointer::Keyboard, KEY_A, true);
        assert!(device.press(&mut host, Pointer::Keyboard, KEY_A, true));
        assert!(!device.press(&mut host, Pointer::Keyboard, KEY_B, false));
        assert_eq!(queued(&device).len(), 2);
        assert_eq!(host.raised, 1);
    }

    #[test]
    fn drops_presses_and_motion_while_the_device_is_closed() {
        let mut host = FakeHost::with_memory(MEMORY_BYTES);
        let mut device = InputDevice::new(true);
        device.set_open(&mut host, KEYBOARD_ONLY);
        assert!(!device.press(&mut host, Pointer::Mouse, BTN_LEFT, true));
        assert!(!device.move_by(&mut host, 4, 0));
        assert!(!device.wheel(&mut host, Pointer::Tablet, 1));
        assert!(!device.move_to(&mut host, 0.5, 0.5));
        assert_eq!(device.dropped(), 4);
        assert_eq!(queued(&device), vec![]);
        assert_eq!(host.raised, 0);
    }

    #[test]
    fn sends_only_the_axes_that_moved() {
        let (mut device, mut host) = open_device();
        assert!(device.move_by(&mut host, 0, -2));
        assert!(device.move_by(&mut host, 0, 0));
        assert_eq!(queued(&device), vec![(1, EV_REL, REL_Y, -2), (1, EV_SYN, SYN_REPORT, 0)]);
        assert_eq!(host.raised, 1);
    }

    #[test]
    fn a_wheel_of_no_clicks_sends_nothing() {
        let (mut device, mut host) = open_device();
        assert!(device.wheel(&mut host, Pointer::Mouse, 0));
        assert!(device.wheel(&mut host, Pointer::Tablet, -1));
        assert_eq!(queued(&device), vec![(2, EV_REL, REL_WHEEL, -1), (2, EV_SYN, SYN_REPORT, 0)]);
    }

    #[test]
    fn places_the_tablet_pointer_and_skips_a_position_it_already_sent() {
        let (mut device, mut host) = open_device();
        assert!(device.move_to(&mut host, 0.5, 2.0));
        assert!(device.move_to(&mut host, 0.5, -1.0));
        assert!(device.move_to(&mut host, 0.5, -1.0));
        assert_eq!(
            queued(&device),
            vec![
                (2, EV_ABS, ABS_X, 16384),
                (2, EV_ABS, ABS_Y, 32767),
                (2, EV_SYN, SYN_REPORT, 0),
                (2, EV_ABS, ABS_Y, 0),
                (2, EV_SYN, SYN_REPORT, 0),
            ]
        );
    }

    #[test]
    fn a_position_that_is_not_a_number_is_always_sent_as_zero() {
        let (mut device, mut host) = open_device();
        device.move_to(&mut host, f64::NAN, 0.0);
        device.move_to(&mut host, f64::NAN, 0.0);
        assert_eq!(
            queued(&device),
            vec![
                (2, EV_ABS, ABS_X, 0),
                (2, EV_ABS, ABS_Y, 0),
                (2, EV_SYN, SYN_REPORT, 0),
                (2, EV_ABS, ABS_X, 0),
                (2, EV_SYN, SYN_REPORT, 0),
            ]
        );
    }

    #[test]
    fn drops_motion_when_the_queue_is_full_but_still_takes_key_changes() {
        let (mut device, mut host) = open_device();
        while device.save().queue.len() < MAX_QUEUED {
            device.move_by(&mut host, 1, 0);
        }
        assert!(!device.move_by(&mut host, 1, 0));
        assert!(!device.move_to(&mut host, 0.1, 0.1));
        assert!(device.press(&mut host, Pointer::Keyboard, KEY_A, true));
        assert_eq!(device.dropped(), 2);
    }

    #[test]
    fn releases_what_is_held_when_its_device_closes() {
        let (mut device, mut host) = open_device();
        device.press(&mut host, Pointer::Keyboard, KEY_B, true);
        device.press(&mut host, Pointer::Keyboard, KEY_A, true);
        device.press(&mut host, Pointer::Mouse, BTN_LEFT, true);
        device.read(&mut host, BUFFER, ROOM).unwrap();
        device.set_open(&mut host, 0b010);
        assert_eq!(
            queued(&device),
            vec![
                (0, EV_KEY, KEY_B, 0),
                (0, EV_SYN, SYN_REPORT, 0),
                (0, EV_KEY, KEY_A, 0),
                (0, EV_SYN, SYN_REPORT, 0),
            ]
        );
        assert_eq!(device.mask(), 0b010);
    }

    #[test]
    fn forgets_the_tablet_position_when_the_tablet_closes() {
        let (mut device, mut host) = open_device();
        device.move_to(&mut host, 0.5, 0.5);
        device.set_open(&mut host, KEYBOARD_ONLY);
        device.set_open(&mut host, ALL_OPEN);
        device.read(&mut host, BUFFER, ROOM).unwrap();
        device.move_to(&mut host, 0.5, 0.5);
        assert_eq!(queued(&device).len(), 3);
    }

    #[test]
    fn hands_the_kernel_at_most_what_it_asked_for() {
        let (mut device, mut host) = open_device();
        device.press(&mut host, Pointer::Keyboard, KEY_A, true);
        device.press(&mut host, Pointer::Keyboard, KEY_A, false);
        assert_eq!(device.read(&mut host, BUFFER, 3).unwrap(), 3);
        assert_eq!(host.memory[16..28], [0, 0, 1, 0, 30, 0, 0, 0, 1, 0, 0, 0]);
        assert_eq!(host.memory[40..52], [0, 0, 1, 0, 30, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(host.memory[52..64], [0; 12]);
        assert_eq!(device.read(&mut host, BUFFER, ROOM).unwrap(), 1);
        assert_eq!(device.read(&mut host, BUFFER, ROOM).unwrap(), 0);
        assert_eq!(device.delivered(), 4);
    }

    #[test]
    fn reads_nothing_for_a_room_that_is_not_positive() {
        let (mut device, mut host) = open_device();
        device.press(&mut host, Pointer::Keyboard, KEY_A, true);
        assert_eq!(device.read(&mut host, BUFFER, 0).unwrap(), 0);
        assert_eq!(device.read(&mut host, BUFFER, -1).unwrap(), 0);
        assert_eq!(queued(&device).len(), 2);
    }

    #[test]
    fn keeps_its_events_when_the_kernel_names_memory_it_does_not_have() {
        let (mut device, mut host) = open_device();
        device.press(&mut host, Pointer::Keyboard, KEY_A, true);
        assert!(device.read(&mut host, u64::MAX, ROOM).is_err());
        assert_eq!(queued(&device).len(), 2);
        assert_eq!(device.delivered(), 0);
    }

    #[test]
    fn a_restored_device_releases_what_the_old_session_held() {
        let (mut device, mut host) = open_device();
        device.press(&mut host, Pointer::Keyboard, KEY_A, true);
        device.press(&mut host, Pointer::Mouse, BTN_LEFT, true);
        let snapshot = device.save();
        let mut restored = InputDevice::new(true);
        let mut fresh_host = FakeHost::with_memory(MEMORY_BYTES);
        restored.restore(&mut fresh_host, &snapshot);
        assert!(restored.probed());
        assert_eq!(restored.mask(), ALL_OPEN);
        assert_eq!(queued(&restored).len(), 8);
        assert_eq!(queued(&restored)[4], (0, EV_KEY, KEY_A, 0));
        assert_eq!(queued(&restored)[6], (1, EV_KEY, BTN_LEFT, 0));
        assert_eq!(fresh_host.raised, 3);
        assert_eq!(restored.save().keys, Vec::<u32>::new());
    }
}
