use vm_host::{SAMPLES_PER_FRAME, SOUND_RING_RATE_HZ, SoundReader};

const MS_PER_SECOND: usize = 1000;
const PRIME_MS: usize = 40;
const FADE_MS: usize = 4;
const RATE: usize = SOUND_RING_RATE_HZ as usize;
const FRAMES_PER_MS: usize = RATE / MS_PER_SECOND;
const PRIME_FRAMES: usize = PRIME_MS * FRAMES_PER_MS;
const FADE_FRAMES: usize = FADE_MS * FRAMES_PER_MS;
const SAMPLE_SCALE: f64 = 32768.0;
const MAX_STEER: f64 = 0.01;
const STEER_PER_SECOND_OF_ERROR: f64 = 0.1;
const FILL_SMOOTHING_SECONDS: f64 = 0.5;
const LOOKAHEAD_FRAMES: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Silent,
    Playing,
}

#[derive(Debug)]
pub struct PcmPlayer {
    ring: SoundReader,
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

fn sample_at(block: &[i16], frame: usize, side: usize) -> f64 {
    f64::from(block.get(frame * SAMPLES_PER_FRAME + side).copied().unwrap_or_default())
}

fn frames_f64(frames: usize) -> f64 {
    f64::from(u32::try_from(frames).unwrap_or(u32::MAX))
}

impl PcmPlayer {
    #[must_use]
    pub fn new(ring: SoundReader) -> Self {
        Self {
            ring,
            mode: Mode::Silent,
            position: 0.0,
            fill: 0.0,
            gain: 0.0,
            starving: false,
            tail_frames: 0,
            last_left: 0.0,
            last_right: 0.0,
            block: Vec::new(),
        }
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
        self.gain = 0.0;
        self.fill = frames_f64(queued);
        self.tail_frames = 0;
    }

    fn steer(&mut self, frames: usize) -> f64 {
        let smoothing =
            (frames_f64(frames) / (f64::from(SOUND_RING_RATE_HZ) * FILL_SMOOTHING_SECONDS)).min(1.0);
        self.fill += (frames_f64(self.ring.queued_frames()) - self.fill) * smoothing;
        if !self.ring.stream_playing() {
            return 1.0;
        }
        let error_seconds = (self.fill - frames_f64(PRIME_FRAMES)) / f64::from(SOUND_RING_RATE_HZ);
        1.0 + (error_seconds * STEER_PER_SECOND_OF_ERROR).clamp(-MAX_STEER, MAX_STEER)
    }

    fn peek(&mut self, frames: usize, ratio: f64) -> usize {
        let reach = self.position + frames_f64(frames) * ratio;
        let wanted = float_to_frames(reach.ceil()) + LOOKAHEAD_FRAMES;
        let count = self.ring.queued_frames().min(wanted);
        self.ring.peek_into(&mut self.block, count);
        count
    }

    fn play(&mut self, left: &mut [f32], right: &mut [f32]) -> usize {
        let ratio = self.steer(left.len());
        let available = self.peek(left.len(), ratio);
        let fade_step = 1.0 / frames_f64(FADE_FRAMES);
        let mut produced = 0;
        while produced < left.len() {
            let index = float_to_frames(self.position.floor());
            if index >= available {
                break;
            }
            let next = if index + 1 < available { index + 1 } else { index };
            let fraction = self.position - frames_f64(index);
            let gain = self.gain;
            self.gain = (gain + fade_step).min(1.0);
            self.last_left =
                mix(sample_at(&self.block, index, 0), sample_at(&self.block, next, 0), fraction) * gain;
            self.last_right =
                mix(sample_at(&self.block, index, 1), sample_at(&self.block, next, 1), fraction) * gain;
            left[produced] = narrow(self.last_left);
            right[produced] = narrow(self.last_right);
            self.position += ratio;
            produced += 1;
        }
        self.consume(available, produced < left.len());
        produced
    }

    fn consume(&mut self, available: usize, ran_dry: bool) {
        let consumed = float_to_frames(self.position.floor()).min(available);
        self.ring.advance(consumed);
        self.position -= frames_f64(consumed);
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
        for index in from..left.len() {
            let scale = frames_f64(self.tail_frames) / frames_f64(FADE_FRAMES);
            left[index] = narrow(self.last_left * scale);
            right[index] = narrow(self.last_right * scale);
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

fn mix(from: f64, to: f64, fraction: f64) -> f64 {
    (from + (to - from) * fraction) / SAMPLE_SCALE
}

#[expect(clippy::cast_possible_truncation)]
fn narrow(value: f64) -> f32 {
    value as f32
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn float_to_frames(value: f64) -> usize {
    value.max(0.0) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use vm_host::sound_ring;

    const BLOCK: usize = 128;

    fn pcm(frames: usize, value: i16) -> Vec<u8> {
        value.to_le_bytes().repeat(frames * SAMPLES_PER_FRAME)
    }

    fn render_blocks(player: &mut PcmPlayer, count: usize) -> Vec<f32> {
        let (mut left, mut right) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
        let mut heard = Vec::new();
        for _ in 0..count {
            player.render(&mut left, &mut right);
            heard.extend_from_slice(&left);
        }
        heard
    }

    #[test]
    fn it_stays_silent_until_the_ring_holds_the_priming_amount() {
        let (writer, reader) = sound_ring();
        writer.describe_stream(SOUND_RING_RATE_HZ, true);
        writer.write(&pcm(PRIME_FRAMES - 1, 16_000));
        let mut player = PcmPlayer::new(reader);
        assert!(render_blocks(&mut player, 2).iter().all(|value| *value == 0.0));
        writer.write(&pcm(PRIME_FRAMES, 16_000));
        assert!(render_blocks(&mut player, 4).iter().any(|value| *value > 0.0));
    }

    #[test]
    fn a_ring_that_runs_dry_while_the_stream_plays_counts_an_underrun_and_starved_frames() {
        let (writer, reader) = sound_ring();
        writer.describe_stream(SOUND_RING_RATE_HZ, true);
        writer.write(&pcm(PRIME_FRAMES, 16_000));
        let mut player = PcmPlayer::new(reader.clone());
        render_blocks(&mut player, PRIME_FRAMES / BLOCK + 8);
        let stats = reader.stats();
        assert_eq!(stats.underruns, 1);
        assert!(stats.starved > 0 && stats.active > stats.starved);
    }

    #[test]
    fn a_stream_that_has_stopped_ends_without_an_underrun() {
        let (writer, reader) = sound_ring();
        writer.describe_stream(SOUND_RING_RATE_HZ, true);
        writer.write(&pcm(BLOCK * 2, 16_000));
        writer.describe_stream(SOUND_RING_RATE_HZ, false);
        let mut player = PcmPlayer::new(reader.clone());
        let heard = render_blocks(&mut player, 6);
        assert!(heard.iter().any(|value| *value > 0.0));
        assert_eq!(reader.stats().underruns, 0);
    }
}
