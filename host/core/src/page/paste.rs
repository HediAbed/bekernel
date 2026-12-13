pub const PASTE_LETTER_CODE: &str = "KeyV";
pub const PASTE_INSERT_CODE: &str = "Insert";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers(u8);

impl Modifiers {
    pub const CTRL: Self = Self(1);
    pub const ALT: Self = Self(2);
    pub const META: Self = Self(4);
    pub const SHIFT: Self = Self(8);
    pub const MASK: u32 = 0xf;

    #[must_use]
    pub fn from_flags(flags: u32) -> Self {
        Self(u8::try_from(flags & Self::MASK).unwrap_or_default())
    }

    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn has(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}

#[must_use]
pub fn is_paste_chord(code: &str, modifiers: Modifiers) -> bool {
    if modifiers.has(Modifiers::ALT) || modifiers.has(Modifiers::META) {
        return false;
    }
    if code == PASTE_LETTER_CODE {
        return modifiers.has(Modifiers::CTRL);
    }
    code == PASTE_INSERT_CODE && modifiers.has(Modifiers::SHIFT) && !modifiers.has(Modifiers::CTRL)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyAction {
    pub code: u32,
    pub down: bool,
}

#[derive(Debug, Default)]
pub struct HeldKeys {
    held: Option<Vec<KeyAction>>,
}

impl HeldKeys {
    #[must_use]
    pub const fn holding(&self) -> bool {
        self.held.is_some()
    }

    pub fn hold(&mut self, first: KeyAction) {
        self.held = Some(vec![first]);
    }

    pub fn apply(&mut self, action: KeyAction) -> Option<KeyAction> {
        match self.held.as_mut() {
            Some(held) => {
                held.push(action);
                None
            }
            None => Some(action),
        }
    }

    pub fn release(&mut self) -> Vec<KeyAction> {
        self.held.take().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_V: u32 = 47;
    const KEY_CTRL: u32 = 29;
    const CTRL: Modifiers = Modifiers::CTRL;
    const SHIFT: Modifiers = Modifiers::SHIFT;

    fn down(code: u32) -> KeyAction {
        KeyAction { code, down: true }
    }

    #[test]
    fn control_v_and_shift_insert_are_paste_chords() {
        assert!(is_paste_chord("KeyV", CTRL));
        assert!(is_paste_chord("Insert", SHIFT));
    }

    #[test]
    fn other_chords_and_modified_chords_are_not_paste() {
        assert!(!is_paste_chord("KeyV", Modifiers::default()));
        assert!(!is_paste_chord("KeyV", CTRL.with(Modifiers::ALT)));
        assert!(!is_paste_chord("KeyV", CTRL.with(Modifiers::META)));
        assert!(!is_paste_chord("Insert", SHIFT.with(Modifiers::CTRL)));
        assert!(!is_paste_chord("KeyC", CTRL));
    }

    #[test]
    fn the_flags_of_the_loader_become_the_modifiers() {
        let flags = Modifiers::CTRL.with(Modifiers::SHIFT);
        assert!(flags.has(Modifiers::CTRL) && flags.has(Modifiers::SHIFT) && !flags.has(Modifiers::ALT));
        assert_eq!(
            Modifiers::from_flags(0x7f),
            Modifiers::CTRL.with(Modifiers::ALT).with(Modifiers::META).with(Modifiers::SHIFT)
        );
    }

    #[test]
    fn keys_pass_straight_through_while_nothing_is_held() {
        let mut keys = HeldKeys::default();
        assert!(!keys.holding());
        assert_eq!(keys.apply(down(KEY_CTRL)), Some(down(KEY_CTRL)));
    }

    #[test]
    fn a_held_paste_key_keeps_every_later_key_in_order_until_released() {
        let mut keys = HeldKeys::default();
        keys.hold(down(KEY_V));
        assert!(keys.holding());
        assert_eq!(keys.apply(KeyAction { code: KEY_V, down: false }), None);
        assert_eq!(keys.release(), vec![down(KEY_V), KeyAction { code: KEY_V, down: false }]);
        assert!(!keys.holding());
        assert_eq!(keys.release(), Vec::new());
    }
}
