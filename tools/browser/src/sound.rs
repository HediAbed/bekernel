use std::time::Duration;

use host_core::{HEADER_BYTES, Word};
use serde_json::{Value, json};

use crate::connection::CALL_DEADLINE;
use crate::error::{BrowserError, Outcome};
use crate::kernel_log::KernelLog;
use crate::keyboard::{enter, tap};
use crate::screen::in_page;
use crate::tab::Tab;
use crate::terminal::{run_command, type_command};

const PROBE_AUDIO: &str = include_str!("../../../tests/browser/page/probe-audio.js");
const REMOVE_AUDIO_API: &str = include_str!("../../../tests/browser/page/remove-audio-api.js");
const AUDIO_STATE: &str = include_str!("../../../tests/browser/page/audio-state.js");
const MEASURE_OUTPUT: &str = include_str!("../../../tests/browser/page/measure-output.js");
const TONE_FILE: &str = "/tmp/tone.wav";
const TONE_HZ: u32 = 1000;
const TONE_RATE: u32 = 48_000;
const TONE_SECONDS: u32 = 5;
const TONE_PEAK: u32 = 9000;
const TONE_PERIOD_FRAMES: u32 = TONE_RATE / TONE_HZ;
const TONE_CYCLES: u32 = TONE_RATE * TONE_SECONDS / TONE_PERIOD_FRAMES;
const ANALYSER_SIZE: u32 = 2048;
const SOUND_LEVEL: f64 = 0.02;
const SILENT_LEVEL: f64 = 0.0001;
const RING_DEADLINE: Duration = Duration::from_secs(120);
const OUTPUT_DEADLINE: Duration = Duration::from_secs(5);
const STEADY: Duration = Duration::from_millis(500);
const END_DEADLINE: Duration = Duration::from_secs(30);
const AFTER_END: Duration = Duration::from_millis(300);
const NO_AUDIO_MESSAGE: &str = "[audio] no sound";
const TIMEOUT: &str = "timeout";
const HALF: u32 = 2;
const FREQUENCY_TOLERANCE: f64 = 0.03;
const RUNNING: &str = "running";

#[derive(Debug, Clone)]
pub struct Reading(pub Value);

impl Reading {
    fn number(&self, field: &str) -> f64 {
        self.0.get(field).and_then(Value::as_f64).unwrap_or(f64::NAN)
    }

    pub fn flag(&self, field: &str) -> bool {
        self.0.get(field).and_then(Value::as_bool).unwrap_or(false)
    }

    pub fn hertz(&self) -> f64 {
        self.number("hertz")
    }

    pub fn peak(&self) -> f64 {
        self.number("peak")
    }

    pub fn silent_after(&self) -> f64 {
        self.number("silentAfter")
    }

    pub fn delay_ms(&self) -> f64 {
        self.number("delayMs")
    }

    pub fn active(&self) -> f64 {
        self.number("active")
    }

    pub fn starved(&self) -> f64 {
        self.number("starved")
    }

    pub fn underruns(&self) -> f64 {
        self.number("underruns")
    }

    pub fn dropped(&self) -> f64 {
        self.number("dropped")
    }
}

#[derive(Debug, Clone)]
pub struct SoundCheck {
    pub contexts_before_action: u64,
    pub audio: Reading,
    pub sound: Reading,
}

fn tone_command() -> String {
    let wave = format!("int({TONE_PEAK}*math.sin(x*math.pi*2/{TONE_PERIOD_FRAMES}))");
    format!(
        "python3 -c \"import math,struct,wave;w=wave.open('{TONE_FILE}','wb');w.setnchannels(2);w.setsampwidth(2);\
         w.setframerate({TONE_RATE});w.writeframes(b''.join(struct.pack('<hh',{wave},{wave})\
         for x in range({TONE_PERIOD_FRAMES}))*{TONE_CYCLES});w.close()\""
    )
}

fn output_deadline() -> Duration {
    RING_DEADLINE + OUTPUT_DEADLINE + STEADY + END_DEADLINE + AFTER_END + CALL_DEADLINE
}

fn ring_layout() -> Value {
    json!({
        "headerWords": HEADER_BYTES / size_of::<i32>(),
        "words": {
            "head": Word::Head.index(),
            "tail": Word::Tail.index(),
            "streamPlaying": Word::StreamPlaying.index(),
            "written": Word::Written.index(),
            "dropped": Word::Dropped.index(),
            "active": Word::Active.index(),
            "starved": Word::Starved.index(),
            "underruns": Word::Underruns.index(),
        },
    })
}

fn output_limits() -> Value {
    json!({
        "soundLevel": SOUND_LEVEL,
        "ring": ring_layout(),
        "ringDeadlineMs": RING_DEADLINE.as_millis(),
        "outputDeadlineMs": OUTPUT_DEADLINE.as_millis(),
        "steadyMs": STEADY.as_millis(),
        "endDeadlineMs": END_DEADLINE.as_millis(),
        "afterEndMs": AFTER_END.as_millis(),
    })
}

pub fn install_audio_probe(tab: &Tab) -> Outcome<()> {
    let source = in_page(PROBE_AUDIO, &[json!(ANALYSER_SIZE)]);
    tab.send("Page.addScriptToEvaluateOnNewDocument", json!({ "source": source })).map(drop)
}

pub fn remove_audio_from_page(tab: &Tab) -> Outcome<()> {
    let source = in_page(REMOVE_AUDIO_API, &[]);
    tab.send("Page.addScriptToEvaluateOnNewDocument", json!({ "source": source })).map(drop)
}

pub fn audio_context_state(tab: &Tab) -> Outcome<Reading> {
    tab.evaluate(&in_page(AUDIO_STATE, &[])).map(Reading)
}

pub fn measure_sound(tab: &Tab) -> Outcome<Reading> {
    run_command(tab, &tone_command())?;
    type_command(tab, &format!("paplay {TONE_FILE}"))?;
    let arguments = [output_limits(), json!(HALF), json!(TIMEOUT)];
    let measured = tab.start_evaluation(&in_page(MEASURE_OUTPUT, &arguments))?;
    tap(tab, &enter())?;
    measured.with_deadline(output_deadline()).wait().map(Reading)
}

pub fn sound_problems(measured: &SoundCheck) -> Vec<String> {
    let mut problems = Vec::new();
    if measured.contexts_before_action != 0 {
        problems.push("the page started audio before any click or key press".to_owned());
    }
    let audio = &measured.audio.0;
    let running = audio.get("state").and_then(Value::as_str) == Some(RUNNING);
    if audio.get("contexts").and_then(Value::as_u64) != Some(1) || !running {
        problems.push(format!("audio did not run after the first click: {audio}"));
    }
    if measured.sound.flag("timedOut") {
        problems.push(format!("the sound of the guest never reached the browser: {}", measured.sound.0));
        return problems;
    }
    let tolerance = f64::from(TONE_HZ) * FREQUENCY_TOLERANCE;
    if (measured.sound.hertz() - f64::from(TONE_HZ)).abs() > tolerance {
        problems.push(format!("the browser got {} Hz instead of {TONE_HZ} Hz", measured.sound.hertz()));
    }
    if measured.sound.silent_after() > SILENT_LEVEL {
        problems.push("the browser kept making sound after the guest stopped".to_owned());
    }
    problems
}

pub fn no_audio_api_said(log: &KernelLog) -> bool {
    log.said(NO_AUDIO_MESSAGE)
}

pub fn contexts_of(audio: &Reading) -> Result<u64, BrowserError> {
    audio
        .0
        .get("contexts")
        .and_then(Value::as_u64)
        .ok_or_else(|| BrowserError::Protocol(format!("the audio state has no contexts: {}", audio.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good() -> SoundCheck {
        SoundCheck {
            contexts_before_action: 0,
            audio: Reading(json!({ "contexts": 1, "state": "running", "sampleRate": 48000 })),
            sound: Reading(json!({ "timedOut": false, "hertz": 1000, "silentAfter": 0 })),
        }
    }

    fn with_sound(sound: Value) -> SoundCheck {
        SoundCheck { sound: Reading(sound), ..good() }
    }

    fn with_audio(audio: Value) -> SoundCheck {
        SoundCheck { audio: Reading(audio), ..good() }
    }

    #[test]
    fn a_page_that_starts_audio_at_the_first_action_and_plays_the_tone_cleanly_has_no_problem() {
        assert_eq!(sound_problems(&good()), Vec::<String>::new());
    }

    #[test]
    fn audio_that_started_before_any_click_or_key_press_is_a_problem() {
        let early = SoundCheck { contexts_before_action: 1, ..good() };
        assert_eq!(sound_problems(&early).len(), 1);
    }

    #[test]
    fn audio_that_never_ran_after_the_first_action_is_a_problem_whether_it_is_missing_or_suspended() {
        assert_eq!(
            sound_problems(&with_audio(json!({ "contexts": 0, "state": null, "sampleRate": 0 }))).len(),
            1
        );
        let suspended = json!({ "contexts": 1, "state": "suspended", "sampleRate": 48000 });
        assert_eq!(sound_problems(&with_audio(suspended)).len(), 1);
    }

    #[test]
    fn sound_that_never_came_through_is_a_problem_and_hides_the_checks_that_need_it() {
        assert_eq!(sound_problems(&with_sound(json!({ "timedOut": true }))).len(), 1);
    }

    #[test]
    fn a_wrong_pitch_is_a_problem_a_pitch_within_three_percent_is_not() {
        let pitch = |hertz| with_sound(json!({ "timedOut": false, "hertz": hertz, "silentAfter": 0 }));
        assert_eq!(sound_problems(&pitch(1100)).len(), 1);
        assert_eq!(sound_problems(&pitch(1020)).len(), 0);
    }

    #[test]
    fn sound_that_goes_on_after_the_guest_stopped_is_a_problem() {
        let loud = with_sound(json!({ "timedOut": false, "hertz": 1000, "silentAfter": 0.5 }));
        assert_eq!(sound_problems(&loud).len(), 1);
    }

    #[test]
    fn the_tone_is_a_one_kilohertz_wave_written_by_python_for_five_seconds() {
        let command = tone_command();
        assert!(command.contains("w.setframerate(48000)"));
        assert!(command.contains("math.sin(x*math.pi*2/48)"));
        assert!(command.contains("for x in range(48))*5000"));
    }
}
