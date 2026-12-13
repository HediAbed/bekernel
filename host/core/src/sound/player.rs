use super::ring::{RingMemory, SAMPLES_PER_FRAME, SOUND_RING_RATE_HZ, SoundRingReader};

pub const PRIME_MS: usize = 40;
pub const FADE_MS: usize = 4;

const MS_PER_SECOND: usize = 1000;
const FRAMES_PER_MS: usize = SOUND_RING_RATE_HZ as usize / MS_PER_SECOND;
const PRIME_FRAMES: usize = PRIME_MS * FRAMES_PER_MS;
const FADE_FRAMES: usize = FADE_MS * FRAMES_PER_MS;
const SAMPLE_SCALE: f64 = 32768.0;
const MAX_STEER: f64 = 0.01;
const STEER_PER_SECOND_OF_ERROR: f64 = 0.1;
const FILL_SMOOTHING_SECONDS: f64 = 0.5;
const LOOKAHEAD_FRAMES: usize = 2;
const UNITY: f64 = 1.0;
const SILENT_LEVEL: f64 = 0.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Silent,
    Playing,
}

#[derive(Debug)]
pub struct PcmPlayer<M> {
    ring: SoundRingReader<M>,
    mode: Mode,
    position: f64,
    fill: f64,
    gain: f64,
    starving: bool,
    tail_frames: usize,
    last_left: f64,
    last_right: f64,
    block: Vec<i16>,
}

fn frames_as_float(frames: usize) -> f64 {
    #[expect(clippy::cast_precision_loss)]
    let wide = frames as f64;
    wide
}

fn whole_frames(position: f64) -> usize {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let whole = position as usize;
    whole
}

fn mix(from: i16, to: i16, fraction: f64) -> f64 {
    let (from, to) = (f64::from(from), f64::from(to));
    (from + (to - from) * fraction) / SAMPLE_SCALE
}

impl<M: RingMemory> PcmPlayer<M> {
    #[must_use]
    pub const fn new(ring: SoundRingReader<M>) -> Self {
        Self {
            ring,
            mode: Mode::Silent,
            position: 0.0,
            fill: 0.0,
            gain: SILENT_LEVEL,
            starving: false,
            tail_frames: 0,
            last_left: SILENT_LEVEL,
            last_right: SILENT_LEVEL,
            block: Vec::new(),
        }
    }

    #[must_use]
    pub const fn ring(&self) -> &SoundRingReader<M> {
        &self.ring
    }

    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len();
        if self.mode == Mode::Silent {
            self.start_if_ready();
        }
        let produced = if self.mode == Mode::Playing { self.play(left, right) } else { 0 };
        self.fill_rest(left, right, produced);
        self.account(frames, produced);
    }

    fn start_if_ready(&mut self) {
        if self.starving && !self.ring.stream_playing() {
            self.starving = false;
        }
        let queued = self.ring.queued_frames();
        let stream_ended = !self.ring.stream_playing() && queued > 0;
        if queued < PRIME_FRAMES && !stream_ended {
            return;
        }
        self.mode = Mode::Playing;
        self.starving = false;
        self.position = 0.0;
        self.gain = SILENT_LEVEL;
        self.fill = frames_as_float(queued);
        self.tail_frames = 0;
    }

    fn steer(&mut self, frames: usize) -> f64 {
        let rate = f64::from(SOUND_RING_RATE_HZ);
        let smoothing = (frames_as_float(frames) / (rate * FILL_SMOOTHING_SECONDS)).min(UNITY);
        self.fill += (frames_as_float(self.ring.queued_frames()) - self.fill) * smoothing;
        if !self.ring.stream_playing() {
            return UNITY;
        }
        let error_seconds = (self.fill - frames_as_float(PRIME_FRAMES)) / rate;
        UNITY + (error_seconds * STEER_PER_SECOND_OF_ERROR).clamp(-MAX_STEER, MAX_STEER)
    }

    fn peek(&mut self, frames: usize, ratio: f64) -> usize {
        let wanted =
            whole_frames((self.position + frames_as_float(frames) * ratio).ceil()) + LOOKAHEAD_FRAMES;
        let count = self.ring.queued_frames().min(wanted);
        self.ring.peek_into(&mut self.block, count);
        count
    }

    fn sample(&self, frame: usize, channel: usize) -> i16 {
        self.block.get(frame * SAMPLES_PER_FRAME + channel).copied().unwrap_or_default()
    }

    fn play(&mut self, left: &mut [f32], right: &mut [f32]) -> usize {
        let ratio = self.steer(left.len());
        let available = self.peek(left.len(), ratio);
        let mut produced = 0;
        while produced < left.len() {
            let index = whole_frames(self.position.floor());
            if index >= available {
                break;
            }
            let next = if index + 1 < available { index + 1 } else { index };
            let fraction = self.position - frames_as_float(index);
            let gain = self.gain;
            self.gain = (gain + UNITY / frames_as_float(FADE_FRAMES)).min(UNITY);
            self.last_left = mix(self.sample(index, 0), self.sample(next, 0), fraction) * gain;
            self.last_right = mix(self.sample(index, 1), self.sample(next, 1), fraction) * gain;
            #[expect(clippy::cast_possible_truncation)]
            {
                left[produced] = self.last_left as f32;
                right[produced] = self.last_right as f32;
            }
            self.position += ratio;
            produced += 1;
        }
        self.consume(available, produced < left.len());
        produced
    }

    fn consume(&mut self, available: usize, ran_dry: bool) {
        let consumed = whole_frames(self.position.floor()).min(available);
        self.ring.advance(consumed);
        self.position -= frames_as_float(consumed);
        if !ran_dry {
            return;
        }
        self.mode = Mode::Silent;
        self.position = 0.0;
        self.tail_frames = FADE_FRAMES;
        self.starving = self.ring.stream_playing();
        if self.starving {
            self.ring.record_underrun();
        }
    }

    fn fill_rest(&mut self, left: &mut [f32], right: &mut [f32], from: usize) {
        let samples = left.iter_mut().zip(right.iter_mut()).skip(from);
        for (left, right) in samples {
            let scale = frames_as_float(self.tail_frames) / frames_as_float(FADE_FRAMES);
            #[expect(clippy::cast_possible_truncation)]
            {
                *left = (self.last_left * scale) as f32;
                *right = (self.last_right * scale) as f32;
            }
            self.tail_frames = self.tail_frames.saturating_sub(1);
        }
    }

    fn account(&self, frames: usize, produced: usize) {
        let starved = if self.starving { frames - produced } else { 0 };
        if produced + starved > 0 {
            self.ring.record_active(produced + starved);
        }
        if starved > 0 {
            self.ring.record_starved(starved);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::super::local::{SoundReader, SoundWriter, sound_ring};
    use super::*;

    const BLOCK_FRAMES: usize = 128;
    const AMPLITUDE: f64 = 16384.0;
    const TONE_HZ: f64 = 1000.0;
    const RATE: f64 = SOUND_RING_RATE_HZ as f64;
    const STEEPNESS_MARGIN: f64 = 1.2;
    const FULL_SCALE: f64 = 32768.0;
    const SECONDS_OF_DRIFT: usize = 8;
    const REPLAY_VECTORS: &str = include_str!("../../../../tests/vectors/pcm-replay.json");

    struct Rig {
        writer: SoundWriter,
        player: PcmPlayer<super::super::local::LocalRing>,
        reader: SoundReader,
        phase: f64,
    }

    fn rig() -> Rig {
        let (writer, reader) = sound_ring();
        reader.attach();
        let player = PcmPlayer::new(reader.clone());
        Rig { writer, player, reader, phase: 0.0 }
    }

    impl Rig {
        fn playing(&self, playing: bool) {
            self.writer.describe_stream(SOUND_RING_RATE_HZ, playing);
        }

        fn feed_tone(&mut self, frames: usize) {
            let mut bytes = Vec::new();
            for _ in 0..frames {
                #[expect(clippy::cast_possible_truncation)]
                let value =
                    (AMPLITUDE * (2.0 * std::f64::consts::PI * self.phase / RATE).sin()).round() as i16;
                bytes.extend(value.to_le_bytes());
                bytes.extend(value.to_le_bytes());
                self.phase = (self.phase + TONE_HZ) % RATE;
            }
            self.writer.write(&bytes);
        }

        fn render(&mut self, blocks: usize) -> Vec<f32> {
            let mut heard = Vec::new();
            for _ in 0..blocks {
                let (mut left, mut right) = ([0.0; BLOCK_FRAMES], [0.0; BLOCK_FRAMES]);
                self.player.render(&mut left, &mut right);
                heard.extend(left);
            }
            heard
        }
    }

    fn blocks_for(milliseconds: usize) -> usize {
        (milliseconds * FRAMES_PER_MS).div_ceil(BLOCK_FRAMES)
    }

    fn frequency_of(samples: &[f32]) -> f64 {
        let crossings = samples.windows(2).filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0)).count();
        frames_as_float(crossings) / 2.0 * (RATE / frames_as_float(samples.len()))
    }

    fn largest_step(samples: &[f32]) -> f64 {
        samples.windows(2).map(|pair| f64::from((pair[1] - pair[0]).abs())).fold(0.0, f64::max)
    }

    fn steepest() -> f64 {
        (AMPLITUDE / FULL_SCALE) * ((2.0 * std::f64::consts::PI * TONE_HZ) / RATE) * STEEPNESS_MARGIN
    }

    #[test]
    fn waits_until_enough_is_queued_before_it_starts_and_stays_silent_meanwhile() {
        let mut rig = rig();
        rig.playing(true);
        rig.feed_tone((PRIME_MS - 10) * FRAMES_PER_MS);
        assert!(rig.render(10).iter().all(|value| *value == 0.0));
        assert_eq!(rig.reader.stats().starved, 0);
        rig.feed_tone(10 * FRAMES_PER_MS);
        assert!(rig.render(10).iter().any(|value| *value != 0.0));
    }

    #[test]
    fn plays_the_tone_it_is_given_at_the_right_pitch_and_level() {
        let mut rig = rig();
        rig.playing(true);
        rig.feed_tone(PRIME_MS * FRAMES_PER_MS);
        let mut played = Vec::new();
        for _ in 0..100 {
            rig.feed_tone(5 * FRAMES_PER_MS);
            played.extend(rig.render(blocks_for(5)));
        }
        let steady = &played[FADE_MS * FRAMES_PER_MS * 4..];
        assert!((frequency_of(steady) - TONE_HZ).abs() < 10.0, "{} Hz", frequency_of(steady));
        let peak = steady.iter().fold(0.0_f64, |largest, value| largest.max(f64::from(value.abs())));
        assert!((peak - AMPLITUDE / FULL_SCALE).abs() < 0.02, "{peak}");
    }

    #[test]
    fn fades_in_at_the_start_and_out_at_the_end_of_a_stream_so_neither_makes_a_click() {
        let mut rig = rig();
        rig.playing(true);
        rig.feed_tone(PRIME_MS * FRAMES_PER_MS);
        rig.playing(false);
        let heard = rig.render(blocks_for(PRIME_MS + 30));
        assert!(largest_step(&heard) <= steepest(), "{} against {}", largest_step(&heard), steepest());
        assert_eq!(heard.last().copied().map(f32::abs), Some(0.0));
    }

    #[test]
    fn plays_out_a_short_stream_that_has_ended_without_waiting_for_more() {
        let mut rig = rig();
        rig.playing(false);
        rig.feed_tone(10 * FRAMES_PER_MS);
        let heard = rig.render(blocks_for(30));
        assert!(heard.iter().any(|value| value.abs() > 0.1));
        assert_eq!(rig.reader.queued_frames(), 0);
        assert_eq!(rig.reader.stats().underruns, 0);
    }

    #[test]
    fn counts_an_underrun_while_the_stream_still_runs_and_fades_out_without_a_step() {
        let mut rig = rig();
        rig.playing(true);
        rig.feed_tone(PRIME_MS * FRAMES_PER_MS);
        let heard = rig.render(blocks_for(PRIME_MS + 40));
        assert!(largest_step(&heard) <= steepest());
        let stats = rig.reader.stats();
        assert_eq!(stats.underruns, 1);
        assert!(stats.starved > 0 && stats.starved < stats.active);
        assert_eq!(heard.last().copied().map(f32::abs), Some(0.0));
    }

    #[test]
    fn does_not_count_the_silence_after_a_stream_has_stopped_as_starvation() {
        let mut rig = rig();
        rig.playing(true);
        rig.feed_tone(PRIME_MS * FRAMES_PER_MS);
        rig.playing(false);
        rig.render(blocks_for(200));
        let stats = rig.reader.stats();
        assert_eq!((stats.starved, stats.underruns), (0, 0));
    }

    #[test]
    fn starts_again_by_itself_when_the_sound_comes_back_after_a_gap() {
        let mut rig = rig();
        rig.playing(true);
        rig.feed_tone(PRIME_MS * FRAMES_PER_MS);
        rig.render(blocks_for(PRIME_MS + 40));
        rig.feed_tone(PRIME_MS * FRAMES_PER_MS);
        let heard = rig.render(blocks_for(30));
        assert!(heard.iter().any(|value| value.abs() > 0.1));
        assert!(rig.reader.stats().starved > 0);
    }

    fn consumed_per_frame(held_ms: usize) -> f64 {
        let mut rig = rig();
        rig.playing(true);
        let total_blocks = blocks_for(SECONDS_OF_DRIFT * MS_PER_SECOND);
        let mut taken = 0_usize;
        for _ in 0..total_blocks {
            let queued = rig.reader.queued_frames();
            if queued < held_ms * FRAMES_PER_MS {
                rig.feed_tone(held_ms * FRAMES_PER_MS - queued);
            }
            let before = rig.reader.queued_frames();
            rig.render(1);
            taken += before - rig.reader.queued_frames();
        }
        frames_as_float(taken) / frames_as_float(total_blocks * BLOCK_FRAMES)
    }

    #[test]
    fn reads_the_ring_a_little_faster_when_it_holds_more_than_the_target_and_a_little_slower_when_less() {
        assert!(consumed_per_frame(PRIME_MS + 200) > 1.004);
        assert!(consumed_per_frame(PRIME_MS + 200) <= 1.0101);
        assert!(consumed_per_frame(PRIME_MS - 20) < 0.998);
        assert!((consumed_per_frame(PRIME_MS) - 1.0).abs() < 0.002);
    }

    #[derive(Deserialize)]
    struct Group {
        #[serde(rename = "fromMs")]
        from_ms: usize,
        count: usize,
        #[serde(rename = "everyMs")]
        every_ms: usize,
        frames: usize,
        playing: bool,
    }

    #[derive(Deserialize)]
    struct Expected {
        starved: u64,
        active: u64,
        underruns: u64,
    }

    #[derive(Deserialize)]
    struct Case {
        name: String,
        groups: Vec<Group>,
        expected: Expected,
    }

    #[derive(Deserialize)]
    struct Vectors {
        #[serde(rename = "blockFrames")]
        block_frames: usize,
        #[serde(rename = "tailMs")]
        tail_ms: usize,
        #[serde(rename = "sampleValue")]
        sample_value: i16,
        cases: Vec<Case>,
    }

    struct Arrival {
        at_ms: usize,
        frames: usize,
        playing: bool,
    }

    fn arrivals_of(groups: &[Group]) -> Vec<Arrival> {
        groups
            .iter()
            .flat_map(|group| {
                (0..group.count).map(|index| Arrival {
                    at_ms: group.from_ms + group.every_ms * index,
                    frames: group.frames,
                    playing: group.playing,
                })
            })
            .collect()
    }

    fn replay(vectors: &Vectors, arrivals: &[Arrival]) -> (u64, u64, u64) {
        let (writer, reader) = sound_ring();
        reader.attach();
        let mut player = PcmPlayer::new(reader.clone());
        let block_ms = frames_as_float(vectors.block_frames) / RATE * frames_as_float(MS_PER_SECOND);
        let first = arrivals.first().map_or(0, |arrival| arrival.at_ms);
        let end = arrivals.last().map_or(0, |arrival| arrival.at_ms) + vectors.tail_ms;
        let (mut left, mut right) = (vec![0.0; vectors.block_frames], vec![0.0; vectors.block_frames]);
        let mut next = 0;
        let mut time = frames_as_float(first);
        while time < frames_as_float(end) {
            while next < arrivals.len() && frames_as_float(arrivals[next].at_ms) <= time {
                let arrival = &arrivals[next];
                writer.describe_stream(SOUND_RING_RATE_HZ, arrival.playing);
                let samples = vec![vectors.sample_value; arrival.frames * SAMPLES_PER_FRAME];
                let bytes: Vec<u8> = samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
                writer.write(&bytes);
                next += 1;
            }
            player.render(&mut left, &mut right);
            time += block_ms;
        }
        let stats = reader.stats();
        (stats.starved, stats.active, stats.underruns)
    }

    #[test]
    fn the_shared_replay_vectors_give_the_statistics_the_desktop_tests_expect() {
        let vectors: Vectors = serde_json::from_str(REPLAY_VECTORS).unwrap();
        assert_eq!(vectors.block_frames, BLOCK_FRAMES);
        for case in &vectors.cases {
            let heard = replay(&vectors, &arrivals_of(&case.groups));
            let expected = (case.expected.starved, case.expected.active, case.expected.underruns);
            assert_eq!(heard, expected, "{}", case.name);
        }
    }
}
