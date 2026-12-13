use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use vm_host::{ClipboardError, Guest};

use super::failure::Outcome;
use super::session::run_as_user_checked;
use super::waiting::wait_for;

const CHANNEL_TIMEOUT: Duration = Duration::from_secs(60);
const TEXT_TIMEOUT: Duration = Duration::from_secs(30);
const LARGE_TEXT_TIMEOUT: Duration = Duration::from_secs(120);
const FILL_BYTE: char = 'a';
const PREVIEW_CHARACTERS: usize = 20;

pub type Texts = Arc<Mutex<Vec<String>>>;

pub fn wait_for_clipboard_channel(guest: &Guest) -> Outcome {
    wait_for("the clipboard channel", CHANNEL_TIMEOUT, || Ok(guest.clipboard().connected().then_some(())))
}

pub fn record_texts(guest: &Guest) -> Texts {
    let texts = Texts::default();
    let sink = texts.clone();
    guest
        .clipboard()
        .on_text(move |text| sink.lock().unwrap_or_else(PoisonError::into_inner).push(text.to_owned()));
    texts
}

pub fn recorded(texts: &Texts) -> Vec<String> {
    texts.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

pub fn guest_clipboard(guest: &Guest) -> Outcome<String> {
    run_as_user_checked(guest, "wl-paste --no-newline")
}

pub fn send_to_guest(guest: &Guest, text: &str) -> Outcome {
    match guest.clipboard().send(text) {
        Ok(()) | Err(ClipboardError::NotApplied) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

pub fn wait_for_guest_clipboard(guest: &Guest, expected: &str) -> Outcome {
    let preview: String = expected.chars().take(PREVIEW_CHARACTERS).collect();
    wait_for(&format!("the text {preview} in the guest clipboard"), TEXT_TIMEOUT, || {
        Ok((guest_clipboard(guest)? == expected).then_some(()))
    })
}

pub fn copy_in_guest(guest: &Guest, text: &str) -> Outcome {
    run_as_user_checked(guest, &format!("printf %s '{text}' | wl-copy"))?;
    Ok(())
}

pub fn copy_bytes_in_guest(guest: &Guest, count: usize) -> Outcome {
    run_as_user_checked(guest, &format!("head -c {count} /dev/zero | tr '\\0' {FILL_BYTE} | wl-copy"))?;
    Ok(())
}

pub fn filled_text(count: usize) -> String {
    FILL_BYTE.to_string().repeat(count)
}

pub fn wait_for_text_within(texts: &Texts, expected: &str, timeout: Duration) -> Outcome {
    let preview: String = expected.chars().take(PREVIEW_CHARACTERS).collect();
    wait_for(&format!("the text {preview} on the host"), timeout, || {
        Ok(recorded(texts).iter().any(|text| text == expected).then_some(()))
    })
}

pub fn wait_for_text(texts: &Texts, expected: &str) -> Outcome {
    wait_for_text_within(texts, expected, TEXT_TIMEOUT)
}

pub fn wait_for_large_text(texts: &Texts, expected: &str) -> Outcome {
    wait_for_text_within(texts, expected, LARGE_TEXT_TIMEOUT)
}

pub fn stay_quiet(duration: Duration) {
    thread::sleep(duration);
}
