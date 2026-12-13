use crate::pcm::{Frame, OUTPUT_RATE_HZ};

const FRACTION_BITS: u32 = 32;
const ONE: i64 = 1 << FRACTION_BITS;

#[derive(Debug, Clone)]
pub struct Resampler {
    rate: u32,
    step: i64,
    phase: i64,
    previous: Option<Frame>,
}

#[expect(clippy::cast_possible_truncation)]
fn between(from: i16, to: i16, fraction: i64) -> i16 {
    let delta = i64::from(to) - i64::from(from);
    (i64::from(from) + ((delta * fraction) >> FRACTION_BITS)) as i16
}

fn interpolated(from: Frame, to: Frame, fraction: i64) -> Frame {
    Frame { left: between(from.left, to.left, fraction), right: between(from.right, to.right, fraction) }
}

impl Resampler {
    #[must_use]
    pub fn new(rate: u32) -> Self {
        Self {
            rate,
            step: (i64::from(rate) << FRACTION_BITS) / i64::from(OUTPUT_RATE_HZ),
            phase: 0,
            previous: None,
        }
    }

    pub fn process(&mut self, input: &[Frame]) -> Vec<Frame> {
        if self.step == ONE {
            return input.to_vec();
        }
        let mut output = Vec::with_capacity(self.output_capacity(input.len()));
        for &next in input {
            if let Some(previous) = self.previous.replace(next) {
                self.emit_between(previous, next, &mut output);
            }
        }
        output
    }

    fn emit_between(&mut self, previous: Frame, next: Frame, output: &mut Vec<Frame>) {
        while self.phase < ONE {
            output.push(interpolated(previous, next, self.phase));
            self.phase += self.step;
        }
        self.phase -= ONE;
    }

    fn output_capacity(&self, input_frames: usize) -> usize {
        let frames = u64::try_from(input_frames).unwrap_or(u64::MAX);
        let scaled = frames.saturating_mul(u64::from(OUTPUT_RATE_HZ)) / u64::from(self.rate);
        usize::try_from(scaled).map_or(input_frames, |scaled| scaled.saturating_add(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(frames: usize) -> Vec<Frame> {
        (0..frames)
            .map(|index| {
                let level = i16::try_from(index % 300).unwrap() * 100;
                Frame { left: level, right: -level }
            })
            .collect()
    }

    #[test]
    fn passes_frames_through_at_the_output_rate() {
        let mut resampler = Resampler::new(OUTPUT_RATE_HZ);
        let input = ramp(10);
        assert_eq!(resampler.process(&input), input);
    }

    #[test]
    fn makes_one_output_frame_per_input_frame_at_half_the_rate() {
        let mut resampler = Resampler::new(OUTPUT_RATE_HZ / 2);
        let output = resampler.process(&ramp(100));
        assert!((197..=199).contains(&output.len()), "{}", output.len());
    }

    #[test]
    fn interpolates_between_neighbours_and_starts_on_the_first_frame() {
        let mut resampler = Resampler::new(OUTPUT_RATE_HZ / 2);
        let output = resampler.process(&[Frame { left: 0, right: 0 }, Frame { left: 1000, right: -1000 }]);
        assert_eq!(output[0], Frame { left: 0, right: 0 });
        assert_eq!(output[1], Frame { left: 500, right: -500 });
    }

    #[test]
    fn gives_the_same_frames_whether_the_input_comes_whole_or_in_pieces() {
        let input = ramp(300);
        let whole = Resampler::new(44_100).process(&input);
        let mut split = Resampler::new(44_100);
        let mut pieces = Vec::new();
        for piece in input.chunks(7) {
            pieces.extend(split.process(piece));
        }
        assert_eq!(pieces, whole);
    }

    #[test]
    fn keeps_the_length_in_proportion_to_the_rates_over_a_long_stream() {
        let mut resampler = Resampler::new(44_100);
        let output = resampler.process(&ramp(30_000));
        let expected = 30_000 * 48_000 / 44_100;
        assert!(output.len().abs_diff(expected) <= 2, "{} against {expected}", output.len());
    }

    #[test]
    fn full_scale_swings_never_wrap_around() {
        let mut resampler = Resampler::new(11_025);
        let input = [Frame { left: i16::MAX, right: i16::MIN }, Frame { left: i16::MIN, right: i16::MAX }];
        let output = resampler.process(&input.repeat(50));
        let largest_step = i32::from(u16::MAX) * 11_025 / 48_000 + 1;
        assert!(output.len() > 100);
        assert!(
            output
                .windows(2)
                .all(|pair| (i32::from(pair[1].left) - i32::from(pair[0].left)).abs() <= largest_step)
        );
    }

    #[test]
    fn a_slow_ramp_stays_a_ramp() {
        let mut resampler = Resampler::new(8_000);
        let output = resampler.process(&ramp(100));
        assert!(output.windows(2).all(|pair| pair[1].left >= pair[0].left));
    }
}
