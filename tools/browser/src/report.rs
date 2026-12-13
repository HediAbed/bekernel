use serde_json::{Value, json};

use crate::desktop::{DesktopMeasure, WithoutAudioMeasure};
use crate::layer_cache::{LayerCache, layer_cache_lines, layer_cache_problems};
use crate::sound::{SoundCheck, sound_problems};

const PERCENT: f64 = 100.0;
const LOAD_DIGITS: usize = 2;
const LEVEL_DIGITS: usize = 3;
const LINE_END: &str = "\n";

#[derive(Debug, Clone)]
pub struct Report {
    pub problems: Vec<String>,
    pub summary: String,
}

impl Report {
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({ "problems": self.problems, "summary": self.summary })
    }
}

fn time_lines(measured: &DesktopMeasure) -> Vec<String> {
    let times = &measured.times;
    let sound_ms = measured.sound.delay_ms();
    let sound_ms = if sound_ms.is_finite() { format!("{sound_ms:.0}") } else { "unknown".to_owned() };
    vec![
        format!("the desktop showing: {} ms", times.boot),
        format!("the desktop settling: {} ms", times.ready),
        format!("the terminal opening: {} ms", times.terminal),
        format!("a key reaching the screen: {} ms", times.key),
        format!("the guest computation: {} ms", times.compute),
        format!("guest sound from the ring reaching the audio output of the page: {sound_ms} ms"),
        format!("text copied in the desktop reaching the clipboard of the page: {} ms", times.copy_to_page),
        format!("text pasted with the paste key showing in the terminal: {} ms", times.paste_to_desktop),
        format!("the editor showing a file: {} ms", times.editor_open),
        format!("typing a line in the editor: {} ms", times.editor_type),
        format!("scrolling the editor: {} ms", times.editor_scroll),
        format!("the web browser showing a page: {} ms", times.browser_open),
    ]
}

fn sound_lines(measured: &DesktopMeasure) -> Vec<String> {
    let sound = &measured.sound;
    let share = if sound.active() == 0.0 { 0.0 } else { sound.starved() / sound.active() * PERCENT };
    vec![
        format!("the browser got a {:.0} Hz tone, peak {:.LEVEL_DIGITS$}", sound.hertz(), sound.peak()),
        format!(
            "the audio buffer ran empty {share:.LOAD_DIGITS$} % of {} frames ({} underruns, {} frames dropped)",
            sound.active(),
            sound.underruns(),
            sound.dropped()
        ),
    ]
}

pub fn describe(
    measured: &DesktopMeasure,
    without_audio: &WithoutAudioMeasure,
    cache: &LayerCache,
) -> String {
    let mut lines = time_lines(measured);
    lines.extend(sound_lines(measured));
    lines.push(format!(
        "without the audio API, the desktop still showed and a key reached the screen in {} ms",
        without_audio.key_ms
    ));
    lines.push(format!("processors: {}", measured.cpus));
    lines.extend(layer_cache_lines(cache));
    lines.extend(measured.kernel_problems.iter().map(|line| format!("the kernel logged: {line}")));
    lines.join(LINE_END)
}

pub fn problems_of(
    measured: &DesktopMeasure,
    without_audio: &WithoutAudioMeasure,
    cache: &LayerCache,
) -> Vec<String> {
    let mut problems = Vec::new();
    if measured.cpus == 0 {
        problems.push("the kernel never reported its processors".to_owned());
    }
    problems.extend(sound_problems(&SoundCheck {
        contexts_before_action: measured.contexts_before_action,
        audio: measured.audio.clone(),
        sound: measured.sound.clone(),
    }));
    if !without_audio.said {
        problems
            .push("the page did not say that it has no sound in a browser without the audio API".to_owned());
    }
    problems.extend(layer_cache_problems(cache));
    problems
}
