use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use tokio::time::{Instant, sleep_until};

#[derive(Debug)]
pub struct Activity {
    started: Instant,
    last_millis: AtomicU64,
}

impl Activity {
    #[must_use]
    pub fn new() -> Self {
        Self { started: Instant::now(), last_millis: AtomicU64::new(0) }
    }

    pub fn touch(&self) {
        let elapsed = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.last_millis.store(elapsed, Ordering::Relaxed);
    }

    pub async fn idle_for(&self, limit: Duration) {
        loop {
            let last = Duration::from_millis(self.last_millis.load(Ordering::Relaxed));
            let deadline = self.started + last + limit;
            if Instant::now() >= deadline {
                return;
            }
            sleep_until(deadline).await;
        }
    }
}

impl Default for Activity {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::sleep;

    use super::*;

    const LIMIT: Duration = Duration::from_millis(100);
    const HALF: Duration = Duration::from_millis(60);

    #[tokio::test(start_paused = true)]
    async fn idle_period_elapses_without_activity() {
        let activity = Activity::new();
        let began = Instant::now();
        activity.idle_for(LIMIT).await;
        assert_eq!(began.elapsed(), LIMIT);
    }

    #[tokio::test(start_paused = true)]
    async fn each_touch_restarts_the_idle_period() {
        let activity = Activity::new();
        let began = Instant::now();
        let watcher = async {
            activity.idle_for(LIMIT).await;
            began.elapsed()
        };
        let toucher = async {
            sleep(HALF).await;
            activity.touch();
            sleep(HALF).await;
            activity.touch();
        };
        let (elapsed, ()) = tokio::join!(watcher, toucher);
        assert_eq!(elapsed, HALF + HALF + LIMIT);
    }

    #[tokio::test(start_paused = true)]
    async fn idle_period_is_measured_from_the_last_touch() {
        let activity = Activity::new();
        activity.idle_for(LIMIT).await;
        activity.touch();
        let began = Instant::now();
        activity.idle_for(LIMIT).await;
        assert_eq!(began.elapsed(), LIMIT);
    }
}
