use std::thread;
use std::time::Duration;

use vm_host::{ExecOptions, Guest, SOUND_RING_RATE_HZ, sound_ring};

use crate::support::failure::{Failure, Outcome, ensure, ensure_eq};
use crate::support::interaction::{has_window, launch};
use crate::support::machine::{DESKTOP_DISPLAY, DesktopOptions, ROOT_USER, boot_desktop};
use crate::support::session::{run_as_user_checked, wait_for_ready_session, window_list};
use crate::support::sound::{
    LOUD, PLAY_TIMEOUT, PULSE_TONE, PYTHON, QUIET, TONE_PROGRAM, WAVE_FILE, WaveTone, wait_for_sound_sink,
    write_wave,
};
use crate::support::sound_capture::{Analysis, SoundRecorder, analyse_tone, replay_through_player};
use crate::support::suite::{Steps, run_suite};
use crate::support::waiting::wait_for;

const ALSA_DEVICE: &str = "hw:0,0";
const NOTHING_PLAYS: Duration = Duration::from_secs(6);
const CHROMIUM_TIMEOUT: Duration = Duration::from_secs(300);
const CHROMIUM_PLAYBACK_S: u32 = 30;
const CHROMIUM_PLAYBACK: Duration = Duration::from_secs(CHROMIUM_PLAYBACK_S as u64);
const CHROMIUM_TONE_MARGIN_S: u32 = 10;
const SILENCE_SETTLE: Duration = Duration::from_secs(3);
const FREQUENCY_TOLERANCE: f64 = 0.01;
const LEVEL_TOLERANCE: f64 = 0.05;
const STEREO_RATIO_TOLERANCE: f64 = 0.1;
const LENGTH_TOLERANCE_S: f64 = 0.1;
const DELAY_BUDGET_MS: u128 = 150;
const MAX_STARVED_SHARE: f64 = 0.25;
const LONG_WAVE_FILE: &str = "/tmp/long-tone.wav";
const CHROMIUM_APP_ID: &str = "chromium";
const CHROMIUM_FLAGS: &str = "--autoplay-policy=no-user-gesture-required";
const FULL_SCALE: f64 = 32768.0;
const NANOSECONDS_PER_MILLISECOND: u128 = 1_000_000;
const SILENCE: i16 = 0;
const DEFAULT_SAMPLE_SPECIFICATION: &str = "Default Sample Specification: s16le 2ch";

#[derive(Debug, Clone, Copy)]
struct AlsaTone {
    rate: u32,
    channels: u32,
    code: u32,
    hz: u32,
    seconds: u32,
    left: i32,
    right: i32,
}

const STEREO_TONE: AlsaTone =
    AlsaTone { rate: 44_100, channels: 2, code: 2, hz: 441, seconds: 2, left: LOUD, right: QUIET };
const EIGHT_BIT_TONE: AlsaTone =
    AlsaTone { rate: 8_000, channels: 1, code: 1, hz: 1_000, seconds: 1, left: LOUD, right: 0 };
const CHROMIUM_TONE: WaveTone = WaveTone {
    rate: SOUND_RING_RATE_HZ,
    hz: 1_000,
    seconds: CHROMIUM_PLAYBACK_S + CHROMIUM_TONE_MARGIN_S,
    left: LOUD,
    right: QUIET,
};

fn play_alsa_tone(guest: &Guest, tone: AlsaTone) -> Outcome<u128> {
    let numbers = [tone.rate, tone.channels, tone.code, tone.hz, tone.seconds].map(|value| value.to_string());
    let amplitudes = [tone.left, tone.right].map(|value| value.to_string());
    let mut args = vec!["-c", TONE_PROGRAM, ALSA_DEVICE];
    args.extend(numbers.iter().chain(amplitudes.iter()).map(String::as_str));
    let result = guest.exec(PYTHON, &args, &ExecOptions::as_user(ROOT_USER).within(PLAY_TIMEOUT))?;
    ensure(result.exit_code == Some(0), || result.stderr.clone())?;
    let start = result.stdout.split_whitespace().next().and_then(|start| start.parse::<u128>().ok());
    start
        .map(|nanoseconds| nanoseconds / NANOSECONDS_PER_MILLISECOND)
        .ok_or_else(|| Failure(format!("the tone program printed {:?}", result.stdout)))
}

fn assert_frequency(analysis: &Analysis, hz: u32) -> Outcome {
    let wanted = f64::from(hz);
    ensure((analysis.hertz - wanted).abs() <= wanted * FREQUENCY_TOLERANCE, || {
        format!("{} Hz instead of {hz} Hz", analysis.hertz)
    })
}

fn assert_levels(analysis: &Analysis, left: i32, right: i32) -> Outcome {
    ensure((analysis.left_peak - f64::from(left) / FULL_SCALE).abs() <= LEVEL_TOLERANCE, || {
        format!("left {}", analysis.left_peak)
    })?;
    if right > 0 {
        let ratio = analysis.right_peak / analysis.left_peak;
        ensure((ratio - f64::from(right) / f64::from(left)).abs() <= STEREO_RATIO_TOLERANCE, || {
            format!("right/left {ratio}")
        })?;
    }
    Ok(())
}

fn assert_length(analysis: &Analysis, seconds: u32) -> Outcome {
    ensure((analysis.sound_seconds - f64::from(seconds)).abs() <= LENGTH_TOLERANCE_S, || {
        format!("{} s", analysis.sound_seconds)
    })
}

fn assert_sound(analysis: &Analysis) -> Outcome {
    ensure_eq(&analysis.silent, &false, || "only silence arrived".to_owned())
}

fn receives_silence_while_nothing_plays(guest: &Guest, recorder: &SoundRecorder) -> Outcome {
    wait_for_ready_session(guest)?;
    thread::sleep(SILENCE_SETTLE);
    let mark = recorder.mark();
    thread::sleep(NOTHING_PLAYS);
    ensure(recorder.samples_since(mark).iter().all(|value| *value == SILENCE), || {
        "sound arrived while nothing played".to_owned()
    })?;
    ensure_eq(&recorder.stream_playing(), &false, || "a stream is playing".to_owned())
}

fn receives_a_stereo_tone_from_alsa(
    guest: &Guest,
    recorder: &SoundRecorder,
    report: &dyn Fn(&str),
) -> Outcome {
    let mark = recorder.mark();
    let written_at = play_alsa_tone(guest, STEREO_TONE)?;
    let analysis = analyse_tone(&recorder.samples_since(mark));
    assert_sound(&analysis)?;
    ensure(recorder.stream_rates().contains(&STEREO_TONE.rate), || {
        format!("stream rates {:?}", recorder.stream_rates())
    })?;
    assert_frequency(&analysis, STEREO_TONE.hz)?;
    assert_levels(&analysis, LOUD, QUIET)?;
    assert_length(&analysis, STEREO_TONE.seconds)?;
    let first = recorder
        .first_sound_since(mark)
        .ok_or_else(|| Failure("no sound reached the recorder".to_owned()))?;
    let arrival = first.wall_ms.checked_sub(written_at);
    let arrival =
        arrival.ok_or_else(|| Failure("the first sound arrived before the guest wrote it".to_owned()))?;
    report(&format!("the first sound reached the ring {arrival} ms after the guest wrote it"));
    ensure(arrival <= DELAY_BUDGET_MS, || {
        format!("{arrival} ms after the guest wrote it, the budget is {DELAY_BUDGET_MS} ms")
    })
}

fn receives_an_eight_bit_mono_tone(guest: &Guest, recorder: &SoundRecorder) -> Outcome {
    let mark = recorder.mark();
    play_alsa_tone(guest, EIGHT_BIT_TONE)?;
    let analysis = analyse_tone(&recorder.samples_since(mark));
    assert_sound(&analysis)?;
    assert_frequency(&analysis, EIGHT_BIT_TONE.hz)?;
    ensure((analysis.left_peak - analysis.right_peak).abs() < LEVEL_TOLERANCE / 10.0, || {
        "the two channels differ".to_owned()
    })?;
    assert_length(&analysis, EIGHT_BIT_TONE.seconds)
}

fn receives_a_pulseaudio_program(guest: &Guest, recorder: &SoundRecorder) -> Outcome {
    wait_for_sound_sink(guest)?;
    write_wave(guest, WAVE_FILE, PULSE_TONE)?;
    let mark = recorder.mark();
    run_as_user_checked(guest, &format!("paplay {WAVE_FILE}"))?;
    let analysis = analyse_tone(&recorder.samples_since(mark));
    assert_sound(&analysis)?;
    assert_frequency(&analysis, PULSE_TONE.hz)?;
    ensure(analysis.right_peak < analysis.left_peak, || "the right channel is not quieter".to_owned())?;
    ensure(recorder.stream_rates().contains(&SOUND_RING_RATE_HZ), || {
        "no stream at the output rate".to_owned()
    })?;
    let info = run_as_user_checked(guest, "pactl info")?;
    let default_rate_line = format!("{DEFAULT_SAMPLE_SPECIFICATION} {SOUND_RING_RATE_HZ}Hz");
    ensure(info.contains(&default_rate_line), || format!("pactl info: {info}"))
}

fn follows_chromium_without_running_dry(
    guest: &Guest,
    recorder: &SoundRecorder,
    report: &dyn Fn(&str),
) -> Outcome {
    write_wave(guest, LONG_WAVE_FILE, CHROMIUM_TONE)?;
    let mark = recorder.mark();
    launch(guest, &format!("chromium {CHROMIUM_FLAGS} file://{LONG_WAVE_FILE}"), CHROMIUM_APP_ID)?;
    wait_for("sound from Chromium", CHROMIUM_TIMEOUT, || Ok(recorder.first_sound_since(mark).map(|_| ())))?;
    let started = recorder.mark();
    thread::sleep(CHROMIUM_PLAYBACK);
    let arrivals = recorder.arrivals_since(started);
    let analysis = analyse_tone(&recorder.samples_since(started));
    ensure_eq(&recorder.dropped_frames(), &0, || "the recorder dropped frames it could not keep".to_owned())?;
    assert_frequency(&analysis, CHROMIUM_TONE.hz)?;
    let replay = replay_through_player(&arrivals);
    let share = if replay.active == 0 {
        1.0
    } else {
        f64::from(u32::try_from(replay.starved).unwrap_or(u32::MAX))
            / f64::from(u32::try_from(replay.active).unwrap_or(u32::MAX))
    };
    report(&format!(
        "Chromium: {:.1} s of sound, {} underruns, buffer empty {:.2} % of the time",
        analysis.sound_seconds,
        replay.underruns,
        share * 100.0
    ));
    ensure(share <= MAX_STARVED_SHARE, || format!("the buffer was empty {} % of the time", share * 100.0))?;
    let shown = has_window(guest, &[&format!("app_id:{CHROMIUM_APP_ID}")])?;
    ensure_eq(&shown, &true, || window_list(guest).unwrap_or_default())
}

fn run_steps(steps: &mut Steps, guest: &Guest, recorder: &SoundRecorder) {
    let report = steps.reporter();
    steps.step("receives nothing but silence while no program plays", || {
        receives_silence_while_nothing_plays(guest, recorder)
    });
    steps.step(
        "receives a 44.1 kHz 16-bit stereo tone from ALSA at the right pitch, level and length",
        || receives_a_stereo_tone_from_alsa(guest, recorder, &report),
    );
    steps.step("receives an 8-bit mono tone from ALSA as stereo 16-bit at the output rate", || {
        receives_an_eight_bit_mono_tone(guest, recorder)
    });
    steps.step(
        "receives a program that plays through PulseAudio, which the first player starts by itself",
        || receives_a_pulseaudio_program(guest, recorder),
    );
    steps.step(
        "receives the sound of Chromium playing a local file and follows it without running dry",
        || follows_chromium_without_running_dry(guest, recorder, &report),
    );
}

#[test]
#[ignore = "boots the desktop image, cargo xtask desktop-tests runs it"]
fn run() -> Result<(), String> {
    run_suite("sound", |steps| {
        let (writer, reader) = sound_ring();
        let recorder = SoundRecorder::start(reader);
        let guest = boot_desktop(&steps.stops(), DESKTOP_DISPLAY, DesktopOptions::default(), Some(writer))?;
        run_steps(steps, &guest, &recorder);
        Ok(())
    })
}
