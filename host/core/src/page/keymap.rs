pub const BTN_LEFT: u32 = 0x110;
pub const BTN_RIGHT: u32 = 0x111;
pub const BTN_MIDDLE: u32 = 0x112;

const KEYS: [(&str, u32); 125] = [
    ("AltLeft", 56),
    ("AltRight", 100),
    ("ArrowDown", 108),
    ("ArrowLeft", 105),
    ("ArrowRight", 106),
    ("ArrowUp", 103),
    ("AudioVolumeDown", 114),
    ("AudioVolumeMute", 113),
    ("AudioVolumeUp", 115),
    ("Backquote", 41),
    ("Backslash", 43),
    ("Backspace", 14),
    ("BracketLeft", 26),
    ("BracketRight", 27),
    ("CapsLock", 58),
    ("Comma", 51),
    ("ContextMenu", 127),
    ("ControlLeft", 29),
    ("ControlRight", 97),
    ("Delete", 111),
    ("Digit0", 11),
    ("Digit1", 2),
    ("Digit2", 3),
    ("Digit3", 4),
    ("Digit4", 5),
    ("Digit5", 6),
    ("Digit6", 7),
    ("Digit7", 8),
    ("Digit8", 9),
    ("Digit9", 10),
    ("End", 107),
    ("Enter", 28),
    ("Equal", 13),
    ("Escape", 1),
    ("F1", 59),
    ("F10", 68),
    ("F11", 87),
    ("F12", 88),
    ("F13", 183),
    ("F14", 184),
    ("F15", 185),
    ("F16", 186),
    ("F17", 187),
    ("F18", 188),
    ("F19", 189),
    ("F2", 60),
    ("F20", 190),
    ("F21", 191),
    ("F22", 192),
    ("F23", 193),
    ("F24", 194),
    ("F3", 61),
    ("F4", 62),
    ("F5", 63),
    ("F6", 64),
    ("F7", 65),
    ("F8", 66),
    ("F9", 67),
    ("Home", 102),
    ("Insert", 110),
    ("IntlBackslash", 86),
    ("IntlRo", 89),
    ("IntlYen", 124),
    ("KeyA", 30),
    ("KeyB", 48),
    ("KeyC", 46),
    ("KeyD", 32),
    ("KeyE", 18),
    ("KeyF", 33),
    ("KeyG", 34),
    ("KeyH", 35),
    ("KeyI", 23),
    ("KeyJ", 36),
    ("KeyK", 37),
    ("KeyL", 38),
    ("KeyM", 50),
    ("KeyN", 49),
    ("KeyO", 24),
    ("KeyP", 25),
    ("KeyQ", 16),
    ("KeyR", 19),
    ("KeyS", 31),
    ("KeyT", 20),
    ("KeyU", 22),
    ("KeyV", 47),
    ("KeyW", 17),
    ("KeyX", 45),
    ("KeyY", 21),
    ("KeyZ", 44),
    ("MetaLeft", 125),
    ("MetaRight", 126),
    ("Minus", 12),
    ("NumLock", 69),
    ("Numpad0", 82),
    ("Numpad1", 79),
    ("Numpad2", 80),
    ("Numpad3", 81),
    ("Numpad4", 75),
    ("Numpad5", 76),
    ("Numpad6", 77),
    ("Numpad7", 71),
    ("Numpad8", 72),
    ("Numpad9", 73),
    ("NumpadAdd", 78),
    ("NumpadComma", 121),
    ("NumpadDecimal", 83),
    ("NumpadDivide", 98),
    ("NumpadEnter", 96),
    ("NumpadEqual", 117),
    ("NumpadMultiply", 55),
    ("NumpadSubtract", 74),
    ("PageDown", 109),
    ("PageUp", 104),
    ("Pause", 119),
    ("Period", 52),
    ("Power", 116),
    ("PrintScreen", 99),
    ("Quote", 40),
    ("ScrollLock", 70),
    ("Semicolon", 39),
    ("ShiftLeft", 42),
    ("ShiftRight", 54),
    ("Slash", 53),
    ("Space", 57),
    ("Tab", 15),
];

#[must_use]
pub fn dom_code_to_linux(code: &str) -> Option<u32> {
    KEYS.binary_search_by_key(&code, |entry| entry.0).ok().map(|index| KEYS[index].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FROZEN: [(&str, u32); 23] = [
        ("Escape", 1),
        ("Digit1", 2),
        ("Digit0", 11),
        ("KeyQ", 16),
        ("KeyA", 30),
        ("KeyZ", 44),
        ("Enter", 28),
        ("Space", 57),
        ("ControlLeft", 29),
        ("ShiftLeft", 42),
        ("AltLeft", 56),
        ("F1", 59),
        ("F10", 68),
        ("F11", 87),
        ("F12", 88),
        ("ArrowUp", 103),
        ("ArrowLeft", 105),
        ("ArrowRight", 106),
        ("ArrowDown", 108),
        ("Delete", 111),
        ("MetaLeft", 125),
        ("F13", 183),
        ("F24", 194),
    ];

    #[test]
    fn the_browser_key_codes_map_to_the_frozen_linux_key_codes() {
        for (code, linux) in FROZEN {
            assert_eq!(dom_code_to_linux(code), Some(linux), "{code}");
        }
    }

    #[test]
    fn a_code_without_a_linux_key_maps_to_nothing() {
        assert_eq!(dom_code_to_linux("Unidentified"), None);
        assert_eq!(dom_code_to_linux(""), None);
    }

    #[test]
    fn the_table_is_sorted_and_has_no_duplicate_codes() {
        assert!(KEYS.windows(2).all(|pair| pair[0].0 < pair[1].0));
    }

    #[test]
    fn the_tablet_buttons_follow_the_linux_button_numbers() {
        assert_eq!((BTN_LEFT, BTN_RIGHT, BTN_MIDDLE), (0x110, 0x111, 0x112));
    }
}
