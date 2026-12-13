use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use vm_host::{SAMPLES_PER_FRAME, SOUND_RING_RATE_HZ, SoundReader, sound_ring};

use super::pcm_player::PcmPlayer;

const DRAIN_INTERVAL: Duration = Duration::from_millis(1);
const DRAIN_FRAMES: usize = 8192;
const AUDIBLE_FRACTION: f64 = 0.01;
const FULL_SCALE: f64 = 32768.0;
const EDGE_TRIM: f64 = 0.1;
const CROSSINGS_PER_CYCLE: f64 = 2.0;
const BLOCK_FRAMES: usize = 128;
const MS_PER_SECOND: f64 = 1000.0;
const REPLAY_TAIL_MS: f64 = 200.0;
const MAX_RECORDED_SECONDS: usize = 300;
const MAX_RECORDED_FRAMES: usize = MAX_RECORDED_SECONDS * SOUND_RING_RATE_HZ as usize;

fn rate() -> f64 {
    f64::from(SOUND_RING_RATE_HZ)
}

fn count(value: usize) -> f64 {
    f64::from(u32::try_from(value).unwrap_or(u32::MAX))
}

#[derive(Debug, Clone)]
pub struct Arrival {
    pub at_ms: f64,
    pub wall_ms: u128,
    pub samples: Vec<i16>,
    pub playing: bool,
}

#[derive(Debug, Default)]
struct Captured {
    chunks: Vec<Arrival>,
    rates: BTreeSet<u32>,
    kept_frames: usize,
    dropped_frames: usize,
}

#[derive(Debug)]
pub struct SoundRecorder {
    reader: SoundReader,
    captured: Arc<Mutex<Captured>>,
    stopping: Arc<AtomicBool>,
    drain: Option<JoinHandle<()>>,
}

fn drain_once(reader: &SoundReader, captured: &Mutex<Captured>, playing_before: &mut bool, origin: Instant) {
    let stats = reader.stats();
    let samples = reader.take(DRAIN_FRAMES);
    let changed = stats.stream_playing != *playing_before;
    *playing_before = stats.stream_playing;
    let mut captured = captured.lock().unwrap_or_else(PoisonError::into_inner);
    if stats.stream_rate != 0 {
        captured.rates.insert(stats.stream_rate);
    }
    if samples.is_empty() && !changed {
        return;
    }
    let frames = samples.len() / SAMPLES_PER_FRAME;
    let samples = if captured.kept_frames + frames > MAX_RECORDED_FRAMES {
        captured.dropped_frames += frames;
        Vec::new()
    } else {
        captured.kept_frames += frames;
        samples
    };
    let wall_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis());
    captured.chunks.push(Arrival {
        at_ms: origin.elapsed().as_secs_f64() * MS_PER_SECOND,
        wall_ms,
        samples,
        playing: stats.stream_playing,
    });
}

impl SoundRecorder {
    #[must_use]
    pub fn start(reader: SoundReader) -> Self {
        reader.attach();
        let captured = Arc::new(Mutex::new(Captured::default()));
        let stopping = Arc::new(AtomicBool::new(false));
        let (sink, stop, source) = (captured.clone(), stopping.clone(), reader.clone());
        let origin = Instant::now();
        let drain = thread::spawn(move || {
            let mut playing = false;
            while !stop.load(Ordering::SeqCst) {
                drain_once(&source, &sink, &mut playing, origin);
                thread::sleep(DRAIN_INTERVAL);
            }
        });
        Self { reader, captured, stopping, drain: Some(drain) }
    }

    fn captured(&self) -> MutexGuard<'_, Captured> {
        self.captured.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[must_use]
    pub fn stream_playing(&self) -> bool {
        self.reader.stats().stream_playing
    }

    #[must_use]
    pub fn stream_rates(&self) -> Vec<u32> {
        self.captured().rates.iter().copied().collect()
    }

    #[must_use]
    pub fn dropped_frames(&self) -> usize {
        self.captured().dropped_frames
    }

    #[must_use]
    pub fn mark(&self) -> usize {
        self.captured().chunks.len()
    }

    #[must_use]
    pub fn arrivals_since(&self, mark: usize) -> Vec<Arrival> {
        self.captured().chunks.get(mark..).map_or_else(Vec::new, <[Arrival]>::to_vec)
    }

    #[must_use]
    pub fn samples_since(&self, mark: usize) -> Vec<i16> {
        self.arrivals_since(mark).into_iter().flat_map(|chunk| chunk.samples).collect()
    }

    #[must_use]
    pub fn first_sound_since(&self, mark: usize) -> Option<Arrival> {
        self.arrivals_since(mark).into_iter().find(|chunk| chunk.samples.iter().any(|value| *value != 0))
    }

    pub fn stop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        if let Some(drain) = self.drain.take() {
            let _ = drain.join();
        }
        self.reader.detach();
    }
}

impl Drop for SoundRecorder {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Analysis {
    pub silent: bool,
    pub sound_seconds: f64,
    pub left_peak: f64,
    pub right_peak: f64,
    pub hertz: f64,
}

fn channel(samples: &[i16], side: usize) -> Vec<f64> {
    samples
        .as_chunks::<SAMPLES_PER_FRAME>()
        .0
        .iter()
        .map(|frame| f64::from(frame[side]) / FULL_SCALE)
        .collect()
}

fn loudest_in(values: &[f64]) -> f64 {
    values.iter().fold(0.0, |loudest, value| f64::max(loudest, value.abs()))
}

fn audible_range(values: &[f64]) -> Option<(usize, usize)> {
    let threshold = loudest_in(values) * AUDIBLE_FRACTION;
    let first = values.iter().position(|value| value.abs() > threshold)?;
    let last = values.iter().rposition(|value| value.abs() > threshold).filter(|last| *last > first);
    Some((first, last.unwrap_or(first)))
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn trimmed(length: usize) -> usize {
    (count(length) * EDGE_TRIM).floor() as usize
}

fn hertz_of(values: &[f64], first: usize, last: usize) -> f64 {
    let trim = trimmed(last - first);
    let (from, to) = (first + trim, last - trim);
    let crossings =
        (from + 1..=to).filter(|index| (values[index - 1] < 0.0) != (values[*index] < 0.0)).count();
    count(crossings) / CROSSINGS_PER_CYCLE / (count(to - from) / rate())
}

#[must_use]
pub fn analyse_tone(samples: &[i16]) -> Analysis {
    let (left, right) = (channel(samples, 0), channel(samples, 1));
    let silent = Analysis { silent: true, sound_seconds: 0.0, left_peak: 0.0, right_peak: 0.0, hertz: 0.0 };
    let Some((first, last)) = audible_range(&left).filter(|_| loudest_in(&left) != 0.0) else {
        return silent;
    };
    Analysis {
        silent: false,
        sound_seconds: count(last - first) / rate(),
        left_peak: loudest_in(&left),
        right_peak: loudest_in(&right),
        hertz: hertz_of(&left, first, last),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Replay {
    pub starved: u64,
    pub active: u64,
    pub underruns: u64,
}

#[must_use]
pub fn replay_through_player(arrivals: &[Arrival]) -> Replay {
    let (Some(first), Some(last)) = (arrivals.first(), arrivals.last()) else {
        return Replay { starved: 0, active: 0, underruns: 0 };
    };
    let (writer, reader) = sound_ring();
    let mut player = PcmPlayer::new(reader.clone());
    let block_ms = count(BLOCK_FRAMES) / rate() * MS_PER_SECOND;
    let end = last.at_ms + REPLAY_TAIL_MS;
    let (mut left, mut right) = (vec![0.0_f32; BLOCK_FRAMES], vec![0.0_f32; BLOCK_FRAMES]);
    let mut next = 0;
    let mut time = first.at_ms;
    while time < end {
        while let Some(chunk) = arrivals.get(next).filter(|chunk| chunk.at_ms <= time) {
            writer.describe_stream(SOUND_RING_RATE_HZ, chunk.playing);
            let bytes: Vec<u8> = chunk.samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
            writer.write(&bytes);
            next += 1;
        }
        player.render(&mut left, &mut right);
        time += block_ms;
    }
    let stats = reader.stats();
    Replay { starved: stats.starved, active: stats.active, underruns: stats.underruns }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPLAY_VECTORS: &str = include_str!("../../../../../tests/vectors/pcm-replay.json");

    const HZ: usize = 1_000;
    const PEAK: f64 = 12_000.0;

    fn stereo_tone(frames: usize, left_peak: f64, right_peak: f64) -> Vec<i16> {
        let mut samples = Vec::new();
        for step in 0..frames {
            let angle = std::f64::consts::TAU * count(step) * count(HZ) / rate();
            for peak in [left_peak, right_peak] {
                #[expect(clippy::cast_possible_truncation)]
                samples.push((angle.sin() * peak) as i16);
            }
        }
        samples
    }

    #[test]
    fn a_tone_reads_back_with_its_pitch_levels_and_length() {
        let samples = stereo_tone(SOUND_RING_RATE_HZ as usize, PEAK, PEAK / 2.0);
        let analysis = analyse_tone(&samples);
        assert!(!analysis.silent);
        assert!((analysis.hertz - count(HZ)).abs() < count(HZ) * 0.01, "{}", analysis.hertz);
        assert!((analysis.left_peak - PEAK / FULL_SCALE).abs() < 0.01);
        assert!((analysis.right_peak / analysis.left_peak - 0.5).abs() < 0.05);
        assert!((analysis.sound_seconds - 1.0).abs() < 0.01);
    }

    #[test]
    fn silence_and_nothing_are_reported_as_silent() {
        assert!(analyse_tone(&[0; 64]).silent);
        assert!(analyse_tone(&[]).silent);
    }

    #[test]
    fn the_recorder_hands_out_what_a_writer_queued_once_a_consumer_is_attached() {
        let (writer, reader) = sound_ring();
        let recorder = SoundRecorder::start(reader);
        assert!(writer.consumer_attached());
        writer.describe_stream(SOUND_RING_RATE_HZ, true);
        writer.write(&[1, 0, 2, 0, 3, 0, 4, 0]);
        let deadline = Instant::now() + Duration::from_secs(10);
        while recorder.samples_since(0).len() < 4 && Instant::now() < deadline {
            thread::sleep(DRAIN_INTERVAL);
        }
        assert_eq!(recorder.samples_since(0), [1, 2, 3, 4]);
        assert_eq!(recorder.stream_rates(), [SOUND_RING_RATE_HZ]);
        assert!(recorder.first_sound_since(0).is_some());
    }

    #[test]
    fn a_replay_of_a_steady_supply_has_no_underrun_and_one_that_stops_short_has_one() {
        let mut steady: Vec<Arrival> = (0..200)
            .map(|index| Arrival {
                at_ms: f64::from(index) * 10.0,
                wall_ms: 0,
                samples: stereo_tone(480, PEAK, PEAK),
                playing: true,
            })
            .collect();
        steady.push(Arrival { at_ms: 2_000.0, wall_ms: 0, samples: Vec::new(), playing: false });
        assert_eq!(replay_through_player(&steady).underruns, 0);
        let mut gapped = steady.clone();
        gapped.iter_mut().skip(100).for_each(|arrival| arrival.at_ms += 300.0);
        let replay = replay_through_player(&gapped);
        assert!(replay.underruns >= 1 && replay.starved > 0, "{replay:?}");
        let cut_short =
            [Arrival { at_ms: 0.0, wall_ms: 0, samples: stereo_tone(4_800, PEAK, PEAK), playing: true }];
        assert_eq!(replay_through_player(&cut_short).underruns, 1);
        assert_eq!(replay_through_player(&[]), Replay { starved: 0, active: 0, underruns: 0 });
    }

    fn arrivals_of(case: &serde_json::Value, value: i16) -> Vec<Arrival> {
        let mut arrivals = Vec::new();
        for group in case["groups"].as_array().unwrap() {
            let (from, every) = (group["fromMs"].as_f64().unwrap(), group["everyMs"].as_f64().unwrap());
            let frames = usize::try_from(group["frames"].as_u64().unwrap()).unwrap();
            for index in 0..group["count"].as_u64().unwrap() {
                arrivals.push(Arrival {
                    at_ms: from + every * f64::from(u32::try_from(index).unwrap()),
                    wall_ms: 0,
                    samples: vec![value; frames * SAMPLES_PER_FRAME],
                    playing: group["playing"].as_bool().unwrap(),
                });
            }
        }
        arrivals
    }

    #[test]
    fn the_shared_replay_vectors_give_the_same_player_statistics_here_and_in_the_shared_vectors() {
        let vectors: serde_json::Value = serde_json::from_str(REPLAY_VECTORS).unwrap();
        assert_eq!(usize::try_from(vectors["blockFrames"].as_u64().unwrap()).unwrap(), BLOCK_FRAMES);
        assert!((vectors["tailMs"].as_f64().unwrap() - REPLAY_TAIL_MS).abs() < f64::EPSILON);
        let value = i16::try_from(vectors["sampleValue"].as_i64().unwrap()).unwrap();
        for case in vectors["cases"].as_array().unwrap() {
            let replay = replay_through_player(&arrivals_of(case, value));
            let expected = &case["expected"];
            let wanted = Replay {
                starved: expected["starved"].as_u64().unwrap(),
                active: expected["active"].as_u64().unwrap(),
                underruns: expected["underruns"].as_u64().unwrap(),
            };
            assert_eq!(replay, wanted, "{}", case["name"]);
        }
    }
}
