use std::collections::HashMap;

use device_net_stack::TimerId;

#[derive(Debug, Clone, Copy)]
struct Entry {
    deadline: u64,
    period: Option<u64>,
}

#[derive(Debug, Default)]
pub struct Timers {
    entries: HashMap<TimerId, Entry>,
}

impl Timers {
    pub fn arm(&mut self, id: TimerId, delay: u64, period: Option<u64>, now: u64) {
        self.entries.insert(id, Entry { deadline: now.saturating_add(delay), period });
    }

    pub fn clear(&mut self, id: TimerId) {
        self.entries.remove(&id);
    }

    #[must_use]
    pub fn next_in(&self, now: u64) -> Option<u64> {
        self.entries.values().map(|entry| entry.deadline.saturating_sub(now)).min()
    }

    pub fn take_due(&mut self, now: u64) -> Vec<TimerId> {
        let mut due: Vec<(u64, TimerId)> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.deadline <= now)
            .map(|(id, entry)| (entry.deadline, *id))
            .collect();
        due.sort_unstable();
        for (_, id) in &due {
            match self.entries.get(id).and_then(|entry| entry.period) {
                Some(period) => {
                    if let Some(entry) = self.entries.get_mut(id) {
                        entry.deadline = now.saturating_add(period);
                    }
                }
                None => {
                    self.entries.remove(id);
                }
            }
        }
        due.into_iter().map(|(_, id)| id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: u64 = 10;

    #[test]
    fn a_timer_fires_once_after_its_delay_and_a_repeating_one_fires_again() {
        let mut timers = Timers::default();
        timers.arm(1, STEP, None, 0);
        timers.arm(2, STEP, Some(STEP), 0);
        assert_eq!(timers.take_due(0), Vec::<TimerId>::new());
        assert_eq!(timers.take_due(STEP), [1, 2]);
        assert_eq!(timers.take_due(STEP * 2), [2]);
        assert_eq!(timers.take_due(STEP * 2), Vec::<TimerId>::new());
    }

    #[test]
    fn a_cleared_timer_never_fires_and_the_next_deadline_is_the_nearest() {
        let mut timers = Timers::default();
        timers.arm(1, STEP, None, 0);
        timers.arm(2, STEP * 3, None, 0);
        assert_eq!(timers.next_in(0), Some(STEP));
        timers.clear(1);
        assert_eq!(timers.next_in(0), Some(STEP * 3));
        assert_eq!(timers.take_due(STEP), Vec::<TimerId>::new());
    }
}
