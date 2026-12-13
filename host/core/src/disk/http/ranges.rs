use super::{FIRST_AHEAD_CHUNKS, WINDOW_GROWTH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Stored,
    Pending,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    pub runs: Vec<(u64, u64)>,
    pub first_miss: Option<u64>,
}

pub fn plan_read(first: u64, last: u64, max_chunks: u64, availability: impl Fn(u64) -> Availability) -> Plan {
    let mut plan = Plan::default();
    let mut run_start: Option<u64> = None;
    for chunk in first..=last {
        match availability(chunk) {
            Availability::Stored | Availability::Pending => close_run(&mut plan, &mut run_start, chunk),
            Availability::Missing => {
                let start = *run_start.get_or_insert(chunk);
                plan.first_miss.get_or_insert(chunk);
                if chunk - start + 1 >= max_chunks {
                    close_run(&mut plan, &mut run_start, chunk + 1);
                }
            }
        }
    }
    close_run(&mut plan, &mut run_start, last + 1);
    plan
}

fn close_run(plan: &mut Plan, run_start: &mut Option<u64>, end: u64) {
    if let Some(start) = run_start.take() {
        plan.runs.push((start, end));
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Ahead {
    pub end: Option<u64>,
    pub window: u64,
}

pub fn ahead_start(
    first_miss: Option<u64>,
    last: u64,
    ahead: Ahead,
    max_window: u64,
    previous_known: bool,
) -> Option<(u64, u64)> {
    match first_miss {
        Some(miss) if miss > 0 && previous_known => {
            let window =
                if Some(miss) == ahead.end { ahead.window * WINDOW_GROWTH } else { FIRST_AHEAD_CHUNKS };
            Some((last + 1, window.min(max_window)))
        }
        None => {
            let end = ahead.end?;
            let recent = last >= end.saturating_sub(ahead.window.div_ceil(WINDOW_GROWTH));
            (last < end && recent).then(|| (end, (ahead.window * WINDOW_GROWTH).min(max_window)))
        }
        Some(_) => None,
    }
}

pub fn ahead_stop(from: u64, window: u64, count: u64, taken: impl Fn(u64) -> bool) -> u64 {
    let mut stop = from;
    while stop < count && stop - from < window && !taken(stop) {
        stop += 1;
    }
    stop
}

pub fn finished_chunks(received: usize, total: usize, chunk: usize) -> usize {
    if received >= total { total.div_ceil(chunk) } else { received / chunk }
}

pub fn total_of(content_range: &str) -> Option<u64> {
    let trimmed = content_range.trim_end();
    let (_, digits) = trimmed.rsplit_once('/')?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: u64 = 4;

    fn have(stored: &[u64], pending: &[u64]) -> impl Fn(u64) -> Availability {
        let (stored, pending) = (stored.to_vec(), pending.to_vec());
        move |chunk| {
            if stored.contains(&chunk) {
                Availability::Stored
            } else if pending.contains(&chunk) {
                Availability::Pending
            } else {
                Availability::Missing
            }
        }
    }

    #[test]
    fn a_read_of_stored_chunks_fetches_nothing() {
        let plan = plan_read(2, 4, MAX, have(&[2, 3, 4], &[]));
        assert_eq!(plan, Plan { runs: vec![], first_miss: None });
    }

    #[test]
    fn missing_neighbours_are_one_run_and_a_run_is_cut_at_the_request_limit() {
        assert_eq!(plan_read(0, 2, MAX, have(&[], &[])).runs, [(0, 3)]);
        assert_eq!(plan_read(0, 5, MAX, have(&[], &[])).runs, [(0, 4), (4, 6)]);
    }

    #[test]
    fn a_stored_or_pending_chunk_splits_the_runs_around_it() {
        let plan = plan_read(0, 4, MAX, have(&[2], &[3]));
        assert_eq!(plan, Plan { runs: vec![(0, 2), (4, 5)], first_miss: Some(0) });
    }

    #[test]
    fn the_first_missing_chunk_is_reported_even_when_a_later_run_starts_after_pending_ones() {
        let plan = plan_read(5, 7, MAX, have(&[], &[5, 6]));
        assert_eq!(plan, Plan { runs: vec![(7, 8)], first_miss: Some(7) });
    }

    #[test]
    fn a_sequential_miss_starts_read_ahead_after_the_chunks_read() {
        let first = ahead_start(Some(8), 9, Ahead::default(), 16, true);
        assert_eq!(first, Some((10, FIRST_AHEAD_CHUNKS)));
        let grown = ahead_start(Some(14), 14, Ahead { end: Some(14), window: 4 }, 16, true);
        assert_eq!(grown, Some((15, 8)));
        let capped = ahead_start(Some(14), 14, Ahead { end: Some(14), window: 12 }, 16, true);
        assert_eq!(capped, Some((15, 16)));
    }

    #[test]
    fn a_random_miss_or_a_miss_at_the_start_of_the_image_starts_no_read_ahead() {
        assert_eq!(ahead_start(Some(8), 8, Ahead::default(), 16, false), None);
        assert_eq!(ahead_start(Some(0), 0, Ahead::default(), 16, true), None);
    }

    #[test]
    fn a_hit_near_the_end_of_the_window_extends_it_and_a_hit_far_inside_does_not() {
        let ahead = Ahead { end: Some(20), window: 8 };
        assert_eq!(ahead_start(None, 18, ahead, 16, false), Some((20, 16)));
        assert_eq!(ahead_start(None, 10, ahead, 16, false), None);
        assert_eq!(ahead_start(None, 20, ahead, 16, false), None);
        assert_eq!(ahead_start(None, 3, Ahead::default(), 16, false), None);
    }

    #[test]
    fn the_window_stops_at_the_window_size_the_image_end_and_the_first_chunk_already_taken() {
        assert_eq!(ahead_stop(10, 4, 100, |_| false), 14);
        assert_eq!(ahead_stop(10, 4, 12, |_| false), 12);
        assert_eq!(ahead_stop(10, 4, 100, |chunk| chunk == 12), 12);
        assert_eq!(ahead_stop(10, 4, 100, |chunk| chunk == 10), 10);
    }

    #[test]
    fn a_chunk_is_finished_when_all_its_bytes_arrived_and_the_last_chunk_when_the_body_ends() {
        assert_eq!(finished_chunks(0, 10, 4), 0);
        assert_eq!(finished_chunks(7, 10, 4), 1);
        assert_eq!(finished_chunks(8, 10, 4), 2);
        assert_eq!(finished_chunks(10, 10, 4), 3);
    }

    #[test]
    fn reads_the_total_from_a_content_range() {
        assert_eq!(total_of("bytes 0-99/12345"), Some(12345));
        assert_eq!(total_of("bytes 0-99/12345  "), Some(12345));
        assert_eq!(total_of("bytes 0-99/*"), None);
        assert_eq!(total_of("bytes 0-99/"), None);
        assert_eq!(total_of(""), None);
    }
}
