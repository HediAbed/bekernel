use serde_json::{Map, Value, json};

use crate::error::{BrowserError, Outcome};
use crate::tab::Tab;

const CONTROL_MODIFIER: u32 = 2;
const SHIFT_MODIFIER: u32 = 8;
const NO_MODIFIERS: u32 = 0;
const SPACE_KEY_CODE: u32 = 32;
const SHIFT_KEY_CODE: u32 = 16;
const CONTROL_KEY_CODE: u32 = 17;
const BACKSPACE_KEY_CODE: u32 = 8;
const ENTER_KEY_CODE: u32 = 13;
const PASTE_KEY_CODE: u32 = 86;
const NO_KEY_CODE: u32 = 0;

#[derive(Debug, Clone)]
pub struct Key {
    name: String,
    code: String,
    virtual_code: u32,
    text: Option<String>,
    commands: &'static [&'static str],
}

impl Key {
    fn named(key: &str, code: &str, virtual_code: u32, text: Option<&str>) -> Self {
        Self {
            name: key.to_owned(),
            code: code.to_owned(),
            virtual_code,
            text: text.map(str::to_owned),
            commands: &[],
        }
    }

    fn event(&self, kind: &str, modifiers: u32) -> Value {
        let mut event = Map::new();
        event.insert("type".to_owned(), json!(kind));
        event.insert("key".to_owned(), json!(self.name));
        event.insert("code".to_owned(), json!(self.code));
        event.insert("windowsVirtualKeyCode".to_owned(), json!(self.virtual_code));
        if let Some(text) = &self.text {
            event.insert("text".to_owned(), json!(text));
        }
        if !self.commands.is_empty() {
            event.insert("commands".to_owned(), json!(self.commands));
        }
        event.insert("modifiers".to_owned(), json!(modifiers));
        Value::Object(event)
    }
}

pub fn backspace() -> Key {
    Key::named("Backspace", "Backspace", BACKSPACE_KEY_CODE, None)
}

pub fn enter() -> Key {
    Key::named("Enter", "Enter", ENTER_KEY_CODE, Some("\r"))
}

pub fn letter_a() -> Key {
    Key::named("a", "KeyA", u32::from(b'A'), Some("a"))
}

fn control() -> Key {
    Key::named("Control", "ControlLeft", CONTROL_KEY_CODE, None)
}

fn shift() -> Key {
    Key::named("Shift", "ShiftLeft", SHIFT_KEY_CODE, None)
}

fn paste_key() -> Key {
    Key { commands: &["paste"], ..Key::named("V", "KeyV", PASTE_KEY_CODE, None) }
}

struct Row {
    plain: &'static str,
    shifted: &'static str,
    codes: &'static [&'static str],
}

const ROWS: [Row; 4] = [
    Row {
        plain: "`1234567890-=",
        shifted: "~!@#$%^&*()_+",
        codes: &[
            "Backquote",
            "Digit1",
            "Digit2",
            "Digit3",
            "Digit4",
            "Digit5",
            "Digit6",
            "Digit7",
            "Digit8",
            "Digit9",
            "Digit0",
            "Minus",
            "Equal",
        ],
    },
    Row {
        plain: "qwertyuiop[]\\",
        shifted: "QWERTYUIOP{}|",
        codes: &[
            "KeyQ",
            "KeyW",
            "KeyE",
            "KeyR",
            "KeyT",
            "KeyY",
            "KeyU",
            "KeyI",
            "KeyO",
            "KeyP",
            "BracketLeft",
            "BracketRight",
            "Backslash",
        ],
    },
    Row {
        plain: "asdfghjkl;'",
        shifted: "ASDFGHJKL:\"",
        codes: &[
            "KeyA",
            "KeyS",
            "KeyD",
            "KeyF",
            "KeyG",
            "KeyH",
            "KeyJ",
            "KeyK",
            "KeyL",
            "Semicolon",
            "Quote",
        ],
    },
    Row {
        plain: "zxcvbnm,./",
        shifted: "ZXCVBNM<>?",
        codes: &["KeyZ", "KeyX", "KeyC", "KeyV", "KeyB", "KeyN", "KeyM", "Comma", "Period", "Slash"],
    },
];

struct Typed {
    key: Key,
    modifiers: u32,
}

fn virtual_key_of(character: char) -> u32 {
    if character.is_ascii_alphanumeric() { u32::from(character.to_ascii_uppercase()) } else { NO_KEY_CODE }
}

fn typed_in_row(row: &Row, character: char) -> Option<Typed> {
    let as_plain = row.plain.chars().position(|candidate| candidate == character);
    let as_shifted = row.shifted.chars().position(|candidate| candidate == character);
    let (index, modifiers) = match (as_plain, as_shifted) {
        (Some(index), _) => (index, NO_MODIFIERS),
        (None, Some(index)) => (index, SHIFT_MODIFIER),
        (None, None) => return None,
    };
    let code = row.codes.get(index)?;
    let key =
        Key::named(&character.to_string(), code, virtual_key_of(character), Some(&character.to_string()));
    Some(Typed { key, modifiers })
}

fn typed(character: char) -> Option<Typed> {
    if character == ' ' {
        let key = Key::named(" ", "Space", SPACE_KEY_CODE, Some(" "));
        return Some(Typed { key, modifiers: NO_MODIFIERS });
    }
    ROWS.iter().find_map(|row| typed_in_row(row, character))
}

pub fn tap_with(tab: &Tab, key: &Key, modifiers: u32) -> Outcome<()> {
    tab.send("Input.dispatchKeyEvent", key.event("keyDown", modifiers))?;
    tab.send("Input.dispatchKeyEvent", key.event("keyUp", modifiers)).map(drop)
}

pub fn tap(tab: &Tab, key: &Key) -> Outcome<()> {
    tap_with(tab, key, NO_MODIFIERS)
}

pub type Act<'a> = &'a mut dyn FnMut() -> Outcome<()>;
pub type Around<'a> = &'a mut dyn FnMut(Act<'_>) -> Outcome<()>;

fn press_shift(tab: &Tab, kind: &str, modifiers: Option<u32>) -> Outcome<()> {
    let mut event = shift().event(kind, NO_MODIFIERS);
    match modifiers {
        Some(modifiers) => event["modifiers"] = json!(modifiers),
        None => {
            if let Some(map) = event.as_object_mut() {
                map.remove("modifiers");
            }
        }
    }
    tab.send("Input.dispatchKeyEvent", event).map(drop)
}

fn type_character(tab: &Tab, character: char, around: Around<'_>) -> Outcome<()> {
    let Typed { key, modifiers } = typed(character)
        .ok_or_else(|| BrowserError::scenario(format!("there is no key for {:?}", character.to_string())))?;
    if modifiers == NO_MODIFIERS {
        return around(&mut || tap(tab, &key));
    }
    press_shift(tab, "keyDown", Some(SHIFT_MODIFIER))?;
    around(&mut || tap_with(tab, &key, modifiers))?;
    press_shift(tab, "keyUp", None)
}

pub fn type_text(tab: &Tab, text: &str, around: Around<'_>) -> Outcome<()> {
    text.chars().try_for_each(|character| type_character(tab, character, &mut *around))
}

pub fn press_paste_chord(tab: &Tab) -> Outcome<()> {
    let both = CONTROL_MODIFIER | SHIFT_MODIFIER;
    let paste = paste_key();
    let paste_up = json!({ "type": "keyUp", "key": paste.name, "code": paste.code, "modifiers": both });
    let events = [
        control().event("keyDown", CONTROL_MODIFIER),
        shift().event("keyDown", both),
        paste.event("keyDown", both),
        paste_up,
        shift().event("keyUp", CONTROL_MODIFIER),
        control().event("keyUp", NO_MODIFIERS),
    ];
    events.into_iter().try_for_each(|event| tab.send("Input.dispatchKeyEvent", event).map(drop))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_character_is_its_own_key_without_modifiers() {
        let Typed { key, modifiers } = typed('q').unwrap();
        assert_eq!((key.code.as_str(), key.virtual_code, modifiers), ("KeyQ", u32::from(b'Q'), NO_MODIFIERS));
        assert_eq!(key.text.as_deref(), Some("q"));
    }

    #[test]
    fn a_shifted_character_is_the_key_of_its_plain_neighbour_with_shift() {
        let Typed { key, modifiers } = typed('!').unwrap();
        assert_eq!((key.code.as_str(), key.virtual_code, modifiers), ("Digit1", NO_KEY_CODE, SHIFT_MODIFIER));
        let Typed { key, modifiers } = typed('Q').unwrap();
        assert_eq!((key.code.as_str(), modifiers), ("KeyQ", SHIFT_MODIFIER));
    }

    #[test]
    fn the_space_has_its_own_key_and_an_unknown_character_has_none() {
        assert_eq!(typed(' ').unwrap().key.code, "Space");
        assert!(typed('é').is_none());
    }

    #[test]
    fn every_row_lists_one_code_per_character() {
        for row in &ROWS {
            assert_eq!(row.plain.chars().count(), row.codes.len());
            assert_eq!(row.shifted.chars().count(), row.codes.len());
        }
    }

    #[test]
    fn a_key_event_carries_its_text_only_when_it_has_one() {
        let event = backspace().event("keyDown", NO_MODIFIERS);
        assert!(event.get("text").is_none());
        let event = enter().event("keyDown", NO_MODIFIERS);
        assert_eq!(event["text"], json!("\r"));
        assert_eq!(event["windowsVirtualKeyCode"], json!(ENTER_KEY_CODE));
    }

    #[test]
    fn only_the_paste_key_carries_the_paste_command() {
        assert_eq!(paste_key().event("keyDown", NO_MODIFIERS)["commands"], json!(["paste"]));
        assert!(letter_a().event("keyDown", NO_MODIFIERS).get("commands").is_none());
    }
}
