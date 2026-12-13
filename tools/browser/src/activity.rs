const MS_PER_SECOND: f64 = 1000.0;

#[derive(Debug, Clone, Copy)]
pub struct Sample {
    pub at_ms: f64,
    pub cpu_seconds: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct Trailing {
    pub start_ms: f64,
    pub cores: f64,
}

pub fn trailing_cores(samples: &[Sample], window_ms: f64) -> Option<Trailing> {
    let last = samples.last()?;
    let first = samples.iter().rev().find(|sample| last.at_ms - sample.at_ms >= window_ms)?;
    let seconds = (last.at_ms - first.at_ms) / MS_PER_SECOND;
    Some(Trailing { start_ms: first.at_ms, cores: (last.cpu_seconds - first.cpu_seconds) / seconds })
}

pub fn quiet_start(samples: &[Sample], window_ms: f64, max_cores: f64) -> Option<f64> {
    trailing_cores(samples, window_ms)
        .filter(|trailing| trailing.cores < max_cores)
        .map(|trailing| trailing.start_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW_MS: f64 = 6000.0;
    const MAX_CORES: f64 = 1.5;

    fn series(cores_per_second: &[f64]) -> Vec<Sample> {
        let mut cpu_seconds = 0.0;
        let mut samples = vec![Sample { at_ms: 0.0, cpu_seconds }];
        let mut at_ms = 0.0;
        for cores in cores_per_second {
            cpu_seconds += cores;
            at_ms += MS_PER_SECOND;
            samples.push(Sample { at_ms, cpu_seconds });
        }
        samples
    }

    fn repeated(cores: f64, seconds: usize) -> Vec<f64> {
        vec![cores; seconds]
    }

    #[test]
    fn there_is_no_verdict_before_a_whole_window_has_been_observed() {
        assert!(trailing_cores(&series(&[0.0, 0.0, 0.0]), WINDOW_MS).is_none());
        assert!(quiet_start(&series(&[0.0, 0.0, 0.0]), WINDOW_MS, MAX_CORES).is_none());
        assert!(quiet_start(&[], WINDOW_MS, MAX_CORES).is_none());
    }

    #[test]
    fn a_guest_that_keeps_four_processors_busy_is_not_quiet_however_long_it_is_watched() {
        assert!(quiet_start(&series(&repeated(4.0, 30)), WINDOW_MS, MAX_CORES).is_none());
    }

    #[test]
    fn the_quiet_window_starts_at_the_sample_that_opens_it_not_at_the_sample_that_proves_it() {
        let samples = series(&[8.0, 8.0, 8.0, 8.0, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5]);
        assert!(quiet_start(&samples[..10], WINDOW_MS, MAX_CORES).is_none());
        assert_eq!(quiet_start(&samples, WINDOW_MS, MAX_CORES), Some(5000.0));
    }

    #[test]
    fn a_short_burst_inside_the_window_keeps_the_guest_busy_and_the_window_must_be_clean_again() {
        let burst = series(&[0.5, 0.5, 0.5, 0.5, 0.5, 9.0, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5]);
        assert!(quiet_start(&burst[..11], WINDOW_MS, MAX_CORES).is_none());
        assert_eq!(quiet_start(&burst, WINDOW_MS, MAX_CORES), Some(6000.0));
    }

    #[test]
    fn the_cores_used_are_the_processor_time_over_the_wall_time_of_the_window_whatever_the_sampling_steps() {
        let samples = [
            Sample { at_ms: 0.0, cpu_seconds: 10.0 },
            Sample { at_ms: 2500.0, cpu_seconds: 11.0 },
            Sample { at_ms: 7000.0, cpu_seconds: 13.0 },
            Sample { at_ms: 9000.0, cpu_seconds: 14.0 },
        ];
        let trailing = trailing_cores(&samples, WINDOW_MS).unwrap();
        assert!((trailing.start_ms - 2500.0).abs() < f64::EPSILON);
        assert!((trailing.cores - 3.0 / 6.5).abs() < f64::EPSILON);
    }
}
