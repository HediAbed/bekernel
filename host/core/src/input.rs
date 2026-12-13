use device_input::{InputDevice, Pointer};
use device_kit::Host;
use device_kit::errno::{EFAULT, ENODEV};

const PROBED: i64 = 0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InputCommand {
    Key { code: u32, down: bool },
    TabletButton { code: u32, down: bool },
    TabletWheel { clicks: i32 },
    MoveBy { dx: i32, dy: i32 },
    MoveTo { x: f64, y: f64 },
    ReleaseAll,
}

#[must_use]
pub fn whole_clicks(clicks: f64) -> i32 {
    #[expect(clippy::cast_possible_truncation)]
    let rounded = clicks.round() as i32;
    rounded
}

#[derive(Debug, Default)]
pub struct InputPort {
    device: InputDevice,
}

impl InputPort {
    #[must_use]
    pub fn new(enabled: bool) -> Self {
        Self { device: InputDevice::new(enabled) }
    }

    pub fn init(&mut self) -> i64 {
        if self.device.probe() { PROBED } else { -ENODEV }
    }

    pub fn read(&mut self, host: &mut impl Host, address: u64, max: i64) -> i64 {
        self.device
            .read(host, address, max)
            .ok()
            .and_then(|count| i64::try_from(count).ok())
            .unwrap_or(-EFAULT)
    }

    pub fn set_open(&mut self, host: &mut impl Host, mask: u32) -> u32 {
        self.device.set_open(host, mask);
        self.device.mask()
    }

    pub fn apply(&mut self, host: &mut impl Host, command: InputCommand) -> bool {
        match command {
            InputCommand::Key { code, down } => self.device.press(host, Pointer::Keyboard, code, down),
            InputCommand::TabletButton { code, down } => self.device.press(host, Pointer::Tablet, code, down),
            InputCommand::TabletWheel { clicks } => self.device.wheel(host, Pointer::Tablet, clicks),
            InputCommand::MoveBy { dx, dy } => self.device.move_by(host, dx, dy),
            InputCommand::MoveTo { x, y } => self.device.move_to(host, x, y),
            InputCommand::ReleaseAll => {
                self.device.release_all(host);
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use device_input::Event;
    use device_kit::fake::FakeHost;

    use super::*;

    const MEMORY_BYTES: usize = 256;
    const EVENT_AT: u64 = 16;
    const KEYBOARD_BIT: u32 = 1;
    const TABLET_BIT: u32 = 1 << 2;
    const KEY_A: u32 = 30;
    const BTN_LEFT: u32 = 0x110;
    const EV_KEY: u32 = 1;
    const EV_SYN: u32 = 0;
    const EV_REL: u32 = 2;
    const EV_ABS: u32 = 3;
    const REL_WHEEL: u32 = 8;
    const KEYBOARD_DEVICE: u32 = 0;
    const TABLET_DEVICE: u32 = 2;

    fn memory() -> FakeHost {
        FakeHost::with_memory(MEMORY_BYTES)
    }

    fn opened(mask: u32) -> (InputPort, FakeHost) {
        let mut host = memory();
        let mut port = InputPort::new(true);
        port.set_open(&mut host, mask);
        (port, host)
    }

    fn event_at(host: &FakeHost, index: usize) -> [u8; 12] {
        let start = usize::try_from(EVENT_AT).unwrap() + index * 12;
        host.memory[start..start + 12].try_into().unwrap()
    }

    fn encoded(device: u32, kind: u32, code: u32, value: i32) -> [u8; 12] {
        let mut bytes = Vec::new();
        Event { device, kind, code, value }.encode_into(&mut bytes);
        bytes.try_into().unwrap()
    }

    #[test]
    fn a_disabled_port_refuses_the_probe_and_an_enabled_one_accepts_it() {
        assert_eq!(InputPort::default().init(), -ENODEV);
        assert_eq!(InputPort::new(true).init(), PROBED);
    }

    #[test]
    fn a_key_the_guest_can_read_arrives_as_a_key_event_and_a_sync_report() {
        let (mut port, mut host) = opened(KEYBOARD_BIT);
        assert!(port.apply(&mut host, InputCommand::Key { code: KEY_A, down: true }));
        assert_eq!(host.raised, 1);
        assert_eq!(port.read(&mut host, EVENT_AT, 8), 2);
        assert_eq!(event_at(&host, 0), encoded(KEYBOARD_DEVICE, EV_KEY, KEY_A, 1));
        assert_eq!(event_at(&host, 1), encoded(KEYBOARD_DEVICE, EV_SYN, 0, 0));
    }

    #[test]
    fn a_key_pressed_while_nothing_listens_is_dropped() {
        let (mut port, mut host) = opened(0);
        assert!(!port.apply(&mut host, InputCommand::Key { code: KEY_A, down: true }));
        assert_eq!(host.raised, 0);
        assert_eq!(port.read(&mut host, EVENT_AT, 8), 0);
    }

    #[test]
    fn the_tablet_takes_buttons_wheel_turns_and_positions() {
        let (mut port, mut host) = opened(TABLET_BIT);
        assert!(port.apply(&mut host, InputCommand::TabletButton { code: BTN_LEFT, down: true }));
        assert!(port.apply(&mut host, InputCommand::TabletWheel { clicks: -1 }));
        assert!(port.apply(&mut host, InputCommand::MoveTo { x: 0.5, y: 0.25 }));
        let count = port.read(&mut host, EVENT_AT, 16);
        assert_eq!(count, 7);
        assert_eq!(event_at(&host, 0), encoded(TABLET_DEVICE, EV_KEY, BTN_LEFT, 1));
        assert_eq!(event_at(&host, 2), encoded(TABLET_DEVICE, EV_REL, REL_WHEEL, -1));
        assert_eq!(event_at(&host, 4)[..8], encoded(TABLET_DEVICE, EV_ABS, 0, 0)[..8]);
    }

    #[test]
    fn release_all_lifts_every_key_that_is_held() {
        let (mut port, mut host) = opened(KEYBOARD_BIT);
        port.apply(&mut host, InputCommand::Key { code: KEY_A, down: true });
        port.read(&mut host, EVENT_AT, 8);
        assert!(port.apply(&mut host, InputCommand::ReleaseAll));
        assert_eq!(port.read(&mut host, EVENT_AT, 8), 2);
        assert_eq!(event_at(&host, 0), encoded(KEYBOARD_DEVICE, EV_KEY, KEY_A, 0));
    }

    #[test]
    fn release_all_lifts_a_held_tablet_button() {
        let (mut port, mut host) = opened(TABLET_BIT);
        port.apply(&mut host, InputCommand::TabletButton { code: BTN_LEFT, down: true });
        port.read(&mut host, EVENT_AT, 8);
        assert!(port.apply(&mut host, InputCommand::ReleaseAll));
        assert_eq!(port.read(&mut host, EVENT_AT, 8), 2);
        assert_eq!(event_at(&host, 0), encoded(TABLET_DEVICE, EV_KEY, BTN_LEFT, 0));
    }

    #[test]
    fn closing_the_keyboard_releases_its_held_keys_and_reports_the_open_devices() {
        let (mut port, mut host) = opened(KEYBOARD_BIT | TABLET_BIT);
        port.apply(&mut host, InputCommand::Key { code: KEY_A, down: true });
        assert_eq!(port.set_open(&mut host, TABLET_BIT), TABLET_BIT);
        assert_eq!(port.read(&mut host, EVENT_AT, 8), 4);
        assert_eq!(event_at(&host, 2), encoded(KEYBOARD_DEVICE, EV_KEY, KEY_A, 0));
    }

    #[test]
    fn a_read_into_memory_the_guest_does_not_have_answers_the_fault_errno() {
        let (mut port, mut host) = opened(KEYBOARD_BIT);
        port.apply(&mut host, InputCommand::Key { code: KEY_A, down: true });
        let past_the_end = u64::try_from(MEMORY_BYTES).unwrap();
        assert_eq!(port.read(&mut host, past_the_end, 8), -EFAULT);
    }

    #[test]
    fn a_read_asks_for_no_more_than_is_queued_and_none_for_a_negative_count() {
        let (mut port, mut host) = opened(KEYBOARD_BIT);
        port.apply(&mut host, InputCommand::Key { code: KEY_A, down: true });
        assert_eq!(port.read(&mut host, EVENT_AT, -1), 0);
        assert_eq!(port.read(&mut host, EVENT_AT, i64::MAX), 2);
        assert_eq!(port.read(&mut host, EVENT_AT, 1), 0);
    }

    #[test]
    fn a_wheel_turn_arrives_as_the_whole_clicks_it_rounds_to() {
        let (mut port, mut host) = opened(TABLET_BIT);
        assert!(port.apply(&mut host, InputCommand::TabletWheel { clicks: whole_clicks(2.6) }));
        assert_eq!(port.read(&mut host, EVENT_AT, 8), 2);
        assert_eq!(event_at(&host, 0), encoded(TABLET_DEVICE, EV_REL, REL_WHEEL, 3));
    }

    #[test]
    fn a_relative_move_needs_the_mouse_to_be_open() {
        let (mut port, mut host) = opened(KEYBOARD_BIT);
        assert!(!port.apply(&mut host, InputCommand::MoveBy { dx: 3, dy: 4 }));
    }

    #[test]
    fn wheel_turns_round_to_whole_clicks_without_wrapping() {
        assert_eq!(whole_clicks(1.4), 1);
        assert_eq!(whole_clicks(2.6), 3);
        assert_eq!(whole_clicks(-1.5), -2);
        assert_eq!(whole_clicks(f64::NAN), 0);
        assert_eq!(whole_clicks(1e300), i32::MAX);
        assert_eq!(whole_clicks(-1e300), i32::MIN);
    }
}
