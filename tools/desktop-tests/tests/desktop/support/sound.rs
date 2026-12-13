use std::time::Duration;

use vm_host::{ExecOptions, Guest, SOUND_RING_RATE_HZ};

use super::failure::{Outcome, ensure};
use super::machine::ROOT_USER;
use super::session::run_as_user_checked;
use super::waiting::wait_for;

const SINK_TIMEOUT: Duration = Duration::from_secs(120);
const SINK_QUERY: &str = "pactl list short sinks";
pub const PYTHON: &str = "/usr/bin/python3";
pub const PLAY_TIMEOUT: Duration = Duration::from_secs(120);
pub const LOUD: i32 = 12_000;
pub const QUIET: i32 = 6_000;
pub const WAVE_FILE: &str = "/tmp/tone.wav";

pub const TONE_PROGRAM: &str = r#"
import ctypes, math, struct, sys, time
device = sys.argv[1]
rate, channels, code, hz, seconds, left, right = (int(value) for value in sys.argv[2:])
period = rate // hz
bytes_per_sample = 1 if code == 1 else 2
def sample(value):
    return int(value) // 256 + 128 if code == 1 else int(value)
cycle = b"".join(
    struct.pack("<" + ("B" if code == 1 else "h") * channels, *(sample(math.sin(2 * math.pi * step / period) * peak) for peak in (left, right)[:channels]))
    for step in range(period)
)
data = cycle * (rate * seconds // period)
alsa = ctypes.CDLL("libasound.so.2")
alsa.snd_pcm_writei.restype = ctypes.c_long
alsa.snd_pcm_writei.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_ulong]
pcm = ctypes.c_void_p()
assert alsa.snd_pcm_open(ctypes.byref(pcm), device.encode(), 0, 0) == 0, "open"
assert alsa.snd_pcm_set_params(pcm, code, 3, channels, rate, 0, 50000) == 0, "params"
start = time.time_ns()
written = alsa.snd_pcm_writei(pcm, data, len(data) // (channels * bytes_per_sample))
alsa.snd_pcm_drain(pcm)
alsa.snd_pcm_close(pcm)
print(start, written)
"#;

const WAVE_PROGRAM: &str = r#"
import math, struct, sys, wave
path = sys.argv[1]
rate, hz, seconds, left, right = (int(value) for value in sys.argv[2:])
period = rate // hz
cycle = b"".join(
    struct.pack("<hh", int(math.sin(2 * math.pi * step / period) * left), int(math.sin(2 * math.pi * step / period) * right))
    for step in range(period)
)
with wave.open(path, "wb") as sound:
    sound.setnchannels(2)
    sound.setsampwidth(2)
    sound.setframerate(rate)
    sound.writeframes(cycle * (rate * seconds // period))
"#;

#[derive(Debug, Clone, Copy)]
pub struct WaveTone {
    pub rate: u32,
    pub hz: u32,
    pub seconds: u32,
    pub left: i32,
    pub right: i32,
}

pub const PULSE_TONE: WaveTone =
    WaveTone { rate: SOUND_RING_RATE_HZ, hz: 1_000, seconds: 2, left: LOUD, right: QUIET };

pub fn write_wave(guest: &Guest, path: &str, tone: WaveTone) -> Outcome {
    let numbers = [tone.rate, tone.hz, tone.seconds].map(|value| value.to_string());
    let amplitudes = [tone.left, tone.right].map(|value| value.to_string());
    let mut args = vec!["-c", WAVE_PROGRAM, path];
    args.extend(numbers.iter().chain(amplitudes.iter()).map(String::as_str));
    let result = guest.exec(PYTHON, &args, &ExecOptions::as_user(ROOT_USER))?;
    ensure(result.exit_code == Some(0), || result.stderr.clone())
}

pub fn wait_for_sound_sink(guest: &Guest) -> Outcome {
    wait_for("the PulseAudio sink", SINK_TIMEOUT, || {
        let result = run_as_user_checked(guest, &format!("{SINK_QUERY} 2>/dev/null || true"))?;
        Ok(result.contains("alsa_output").then_some(()))
    })
}
