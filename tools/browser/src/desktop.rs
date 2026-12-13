use std::time::{Duration, Instant};

use serde_json::json;

use crate::chrome::Chrome;
use crate::clipboard::measure_clipboard;
use crate::editor::{
    focus_editor_text, minimize_editor, open_editor, scroll_editor, start_editor, type_in_editor,
};
use crate::error::{BrowserError, Outcome};
use crate::guest_files::prepare_guest_files;
use crate::kernel_log::{KernelLog, kernel_log};
use crate::screen::{POLL, desktop_is_shown, since, until};
use crate::settle::{settle, until_quiet};
use crate::sound::{
    Reading, audio_context_state, contexts_of, install_audio_probe, measure_sound, no_audio_api_said,
    remove_audio_from_page,
};
use crate::tab::Tab;
use crate::terminal::{compute_to_marker, erase_typed_keys, focus_terminal, key_to_screen, open_terminal};
use crate::web::{open_browser, start_browser};
use crate::welcome::close_welcome;

const CONSOLE_QUERY: &str = "?console";
const BOOT_DEADLINE: Duration = Duration::from_secs(240);

#[derive(Debug, Clone)]
pub struct DesktopTimes {
    pub boot: u64,
    pub ready: u64,
    pub terminal: u64,
    pub key: u64,
    pub compute: u64,
    pub copy_to_page: u64,
    pub paste_to_desktop: u64,
    pub editor_open: u64,
    pub editor_type: u64,
    pub editor_scroll: u64,
    pub browser_open: u64,
}

#[derive(Debug, Clone)]
pub struct DesktopMeasure {
    pub times: DesktopTimes,
    pub sound: Reading,
    pub audio: Reading,
    pub contexts_before_action: u64,
    pub cpus: u64,
    pub kernel_problems: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct WithoutAudioMeasure {
    pub key_ms: u64,
    pub said: bool,
}

struct ProgramStages {
    editor_open: u64,
    editor_type: u64,
    editor_scroll: u64,
    browser_open: u64,
}

fn start_program(chrome: &Chrome, tab: &Tab, start: fn(&Tab) -> Outcome<()>) -> Outcome<()> {
    start(tab)?;
    focus_terminal(tab)?;
    until_quiet(chrome).map(drop)
}

fn measure_program_stages(chrome: &Chrome, tab: &Tab) -> Outcome<ProgramStages> {
    prepare_guest_files(tab)?;
    start_program(chrome, tab, start_editor)?;
    start_program(chrome, tab, start_browser)?;
    let editor_open = open_editor(tab)?;
    focus_editor_text(tab)?;
    let editor_type = type_in_editor(tab)?;
    let editor_scroll = scroll_editor(tab)?;
    minimize_editor(tab)?;
    focus_terminal(tab)?;
    Ok(ProgramStages { editor_open, editor_type, editor_scroll, browser_open: open_browser(tab)? })
}

pub fn navigate_to_console(tab: &Tab, url: &str) -> Outcome<()> {
    tab.send("Page.navigate", json!({ "url": format!("{url}{CONSOLE_QUERY}") })).map(drop)
}

pub fn wait_for_desktop(tab: &Tab, failure: &str) -> Outcome<()> {
    until(|| desktop_is_shown(tab), BOOT_DEADLINE, POLL, failure)
}

struct Stages {
    times: DesktopTimes,
    sound: Reading,
    audio: Reading,
    contexts_before_action: u64,
}

fn measure_stages(chrome: &Chrome, tab: &Tab, url: &str, started: Instant) -> Outcome<Stages> {
    install_audio_probe(tab)?;
    chrome.grant_clipboard(url)?;
    navigate_to_console(tab, url)?;
    wait_for_desktop(tab, "the desktop never showed")?;
    let boot = since(started);
    let contexts_before_action = contexts_of(&audio_context_state(tab)?)?;
    let ready = settle(chrome, tab, started)?;
    close_welcome(tab)?;
    let terminal = open_terminal(tab)?;
    let key = key_to_screen(tab)?;
    erase_typed_keys(tab)?;
    let compute = compute_to_marker(tab)?;
    let clipboard = measure_clipboard(tab)?;
    let sound = measure_sound(tab)?;
    let audio = audio_context_state(tab)?;
    let programs = measure_program_stages(chrome, tab)?;
    let times = DesktopTimes {
        boot,
        ready,
        terminal,
        key,
        compute,
        copy_to_page: clipboard.copy_to_page_ms,
        paste_to_desktop: clipboard.paste_to_desktop_ms,
        editor_open: programs.editor_open,
        editor_type: programs.editor_type,
        editor_scroll: programs.editor_scroll,
        browser_open: programs.browser_open,
    };
    Ok(Stages { times, sound, audio, contexts_before_action })
}

#[derive(Debug, Clone, Copy)]
pub struct TerminalTimes {
    pub ready: u64,
    pub terminal: u64,
    pub key: u64,
}

fn reach_terminal(
    chrome: &Chrome,
    tab: &Tab,
    url: &str,
    started: Instant,
    boot_failure: &str,
) -> Outcome<TerminalTimes> {
    navigate_to_console(tab, url)?;
    wait_for_desktop(tab, boot_failure)?;
    let ready = settle(chrome, tab, started)?;
    close_welcome(tab)?;
    let terminal = open_terminal(tab)?;
    Ok(TerminalTimes { ready, terminal, key: key_to_screen(tab)? })
}

pub fn measure_terminal(chrome: &Chrome, tab: &Tab, url: &str) -> Outcome<TerminalTimes> {
    reach_terminal(chrome, tab, url, Instant::now(), "the desktop never showed")
}

fn measure_stages_without_audio_api(chrome: &Chrome, tab: &Tab, url: &str, started: Instant) -> Outcome<u64> {
    remove_audio_from_page(tab)?;
    let boot_failure = "the desktop never showed in a browser without audio";
    Ok(reach_terminal(chrome, tab, url, started, boot_failure)?.key)
}

pub fn measure_desktop_without_audio_api(
    chrome: &Chrome,
    tab: &Tab,
    url: &str,
) -> Outcome<WithoutAudioMeasure> {
    let log = kernel_log(tab);
    let key_ms = measure_stages_without_audio_api(chrome, tab, url, Instant::now())?;
    Ok(WithoutAudioMeasure { key_ms, said: no_audio_api_said(&log) })
}

fn kernel_said(log: &KernelLog) -> String {
    json!({ "cpus": log.cpus(), "kernelProblems": log.problems() }).to_string()
}

pub fn measure_desktop(chrome: &Chrome, tab: &Tab, url: &str) -> Outcome<DesktopMeasure> {
    let log = kernel_log(tab);
    match measure_stages(chrome, tab, url, Instant::now()) {
        Ok(Stages { times, sound, audio, contexts_before_action }) => Ok(DesktopMeasure {
            times,
            sound,
            audio,
            contexts_before_action,
            cpus: log.cpus(),
            kernel_problems: log.problems(),
        }),
        Err(error) => Err(BrowserError::scenario(format!("{error}; the kernel said: {}", kernel_said(&log)))),
    }
}
