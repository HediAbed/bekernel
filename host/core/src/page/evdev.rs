use std::collections::BTreeSet;

use super::control::EVENT_WORDS;
use crate::InputCommand;

pub const INPUT_KEYBOARD: u32 = 0;
pub const INPUT_TABLET: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvdevOp {
    Key,
    MoveTo,
    TabletButton,
    TabletWheel,
    ReleaseAll,
}

impl EvdevOp {
    pub const ALL: [Self; 5] =
        [Self::Key, Self::MoveTo, Self::TabletButton, Self::TabletWheel, Self::ReleaseAll];

    #[must_use]
    pub fn from_word(word: f64) -> Option<Self> {
        Self::ALL.into_iter().find(|op| op.word().to_bits() == word.to_bits())
    }

    #[must_use]
    pub fn word(self) -> f64 {
        f64::from(self as u8)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EvdevEvent {
    pub op: EvdevOp,
    pub first: f64,
    pub second: f64,
}

impl EvdevEvent {
    #[must_use]
    pub fn words(self) -> [f64; EVENT_WORDS] {
        [self.op.word(), self.first, self.second]
    }

    #[must_use]
    pub fn from_words(words: [f64; EVENT_WORDS]) -> Option<Self> {
        let [op, first, second] = words;
        Some(Self { op: EvdevOp::from_word(op)?, first, second })
    }

    #[must_use]
    pub fn command(self) -> InputCommand {
        match self.op {
            EvdevOp::Key => InputCommand::Key { code: code_of(self.first), down: self.second != 0.0 },
            EvdevOp::MoveTo => InputCommand::MoveTo { x: self.first, y: self.second },
            EvdevOp::TabletButton => {
                InputCommand::TabletButton { code: code_of(self.first), down: self.second != 0.0 }
            }
            EvdevOp::TabletWheel => InputCommand::TabletWheel { clicks: crate::whole_clicks(self.first) },
            EvdevOp::ReleaseAll => InputCommand::ReleaseAll,
        }
    }
}

fn code_of(word: f64) -> u32 {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let code = word as u32;
    code
}

#[derive(Debug, Default)]
pub struct RemoteEvdev {
    mask: u32,
    keys: BTreeSet<u32>,
    buttons: BTreeSet<u32>,
    outbox: Vec<EvdevEvent>,
}

impl RemoteEvdev {
    #[must_use]
    pub const fn keyboard_open(&self) -> bool {
        self.mask & (1 << INPUT_KEYBOARD) != 0
    }

    #[must_use]
    pub const fn tablet_open(&self) -> bool {
        self.mask & (1 << INPUT_TABLET) != 0
    }

    pub fn set_mask(&mut self, mask: u32) {
        let closed = self.mask & !mask;
        self.mask = mask;
        if closed & (1 << INPUT_KEYBOARD) != 0 {
            self.keys.clear();
        }
        if closed & (1 << INPUT_TABLET) != 0 {
            self.buttons.clear();
        }
    }

    pub fn key(&mut self, code: u32, down: bool) -> bool {
        let open = self.keyboard_open();
        Self::held(&mut self.keys, &mut self.outbox, open, EvdevOp::Key, code, down)
    }

    pub fn tablet_button(&mut self, code: u32, down: bool) -> bool {
        let open = self.tablet_open();
        Self::held(&mut self.buttons, &mut self.outbox, open, EvdevOp::TabletButton, code, down)
    }

    pub fn move_to(&mut self, x: f64, y: f64) -> bool {
        if !self.tablet_open() {
            return false;
        }
        self.outbox.push(EvdevEvent { op: EvdevOp::MoveTo, first: x, second: y });
        true
    }

    pub fn tablet_wheel(&mut self, clicks: i32) -> bool {
        if !self.tablet_open() {
            return false;
        }
        if clicks != 0 {
            self.outbox.push(EvdevEvent { op: EvdevOp::TabletWheel, first: f64::from(clicks), second: 0.0 });
        }
        true
    }

    pub fn release_all(&mut self) {
        for code in std::mem::take(&mut self.keys) {
            self.outbox.push(EvdevEvent { op: EvdevOp::Key, first: f64::from(code), second: 0.0 });
        }
        for code in std::mem::take(&mut self.buttons) {
            self.outbox.push(EvdevEvent { op: EvdevOp::TabletButton, first: f64::from(code), second: 0.0 });
        }
    }

    pub fn take_events(&mut self) -> Vec<EvdevEvent> {
        std::mem::take(&mut self.outbox)
    }

    fn held(
        set: &mut BTreeSet<u32>,
        outbox: &mut Vec<EvdevEvent>,
        open: bool,
        op: EvdevOp,
        code: u32,
        down: bool,
    ) -> bool {
        let (first, second) = (f64::from(code), f64::from(u8::from(down)));
        if down {
            if !open {
                return false;
            }
            if set.insert(code) {
                outbox.push(EvdevEvent { op, first, second });
            }
            return true;
        }
        if !set.remove(&code) {
            return false;
        }
        outbox.push(EvdevEvent { op, first, second });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_A: u32 = 30;
    const BTN_LEFT: u32 = 0x110;
    const KEYBOARD_BIT: u32 = 1;
    const TABLET_BIT: u32 = 1 << 2;

    fn open(mask: u32) -> RemoteEvdev {
        let mut evdev = RemoteEvdev::default();
        evdev.set_mask(mask);
        evdev
    }

    fn event(op: EvdevOp, first: f64, second: f64) -> EvdevEvent {
        EvdevEvent { op, first, second }
    }

    #[test]
    fn a_key_is_sent_once_while_it_stays_down_and_the_release_only_for_a_held_key() {
        let mut evdev = open(KEYBOARD_BIT);
        assert!(evdev.key(KEY_A, true));
        assert!(evdev.key(KEY_A, true));
        assert!(evdev.key(KEY_A, false));
        assert!(!evdev.key(KEY_A, false));
        assert_eq!(evdev.take_events(), vec![event(EvdevOp::Key, 30.0, 1.0), event(EvdevOp::Key, 30.0, 0.0)]);
    }

    #[test]
    fn a_closed_device_refuses_presses_and_moves() {
        let mut evdev = open(0);
        assert!(!evdev.key(KEY_A, true));
        assert!(!evdev.tablet_button(BTN_LEFT, true));
        assert!(!evdev.move_to(0.5, 0.5));
        assert!(!evdev.tablet_wheel(1));
        assert_eq!(evdev.take_events(), Vec::new());
    }

    #[test]
    fn closing_a_device_forgets_the_keys_held_on_it() {
        let mut evdev = open(KEYBOARD_BIT | TABLET_BIT);
        evdev.key(KEY_A, true);
        evdev.tablet_button(BTN_LEFT, true);
        evdev.take_events();
        evdev.set_mask(TABLET_BIT);
        assert!(!evdev.key(KEY_A, false));
        assert!(evdev.tablet_button(BTN_LEFT, false));
    }

    #[test]
    fn the_wheel_sends_nothing_for_zero_clicks_but_still_reports_the_tablet_open() {
        let mut evdev = open(TABLET_BIT);
        assert!(evdev.tablet_wheel(0));
        assert!(evdev.tablet_wheel(-2));
        assert_eq!(evdev.take_events(), vec![event(EvdevOp::TabletWheel, -2.0, 0.0)]);
    }

    #[test]
    fn release_all_lifts_every_held_key_and_button() {
        let mut evdev = open(KEYBOARD_BIT | TABLET_BIT);
        evdev.key(KEY_A, true);
        evdev.tablet_button(BTN_LEFT, true);
        evdev.take_events();
        evdev.release_all();
        assert_eq!(
            evdev.take_events(),
            vec![event(EvdevOp::Key, 30.0, 0.0), event(EvdevOp::TabletButton, 272.0, 0.0)]
        );
        evdev.release_all();
        assert_eq!(evdev.take_events(), Vec::new());
    }

    #[test]
    fn an_event_survives_its_trip_through_three_words() {
        for op in EvdevOp::ALL {
            let sent = event(op, 3.0, 4.0);
            assert_eq!(EvdevEvent::from_words(sent.words()), Some(sent));
        }
        assert_eq!(EvdevEvent::from_words([99.0, 0.0, 0.0]), None);
    }

    #[test]
    fn events_become_the_machine_input_commands() {
        assert_eq!(event(EvdevOp::Key, 30.0, 1.0).command(), InputCommand::Key { code: 30, down: true });
        assert_eq!(event(EvdevOp::MoveTo, 0.25, 0.75).command(), InputCommand::MoveTo { x: 0.25, y: 0.75 });
        assert_eq!(
            event(EvdevOp::TabletWheel, -2.0, 0.0).command(),
            InputCommand::TabletWheel { clicks: -2 }
        );
        assert_eq!(event(EvdevOp::ReleaseAll, 0.0, 0.0).command(), InputCommand::ReleaseAll);
    }
}
