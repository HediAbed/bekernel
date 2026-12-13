use std::cell::{Cell, RefCell};

use crate::task::Notify;

#[derive(Debug, Default)]
pub struct FlushTracker {
    started: Cell<u64>,
    finished: Cell<u64>,
    waiters: RefCell<Vec<(u64, Notify<()>)>>,
}

impl FlushTracker {
    #[must_use]
    pub fn started(&self) -> u64 {
        self.started.get()
    }

    pub fn begin(&self) -> u64 {
        let next = self.started.get() + 1;
        self.started.set(next);
        next
    }

    pub fn done(&self, sequence: u64) {
        if sequence <= self.finished.get() {
            return;
        }
        self.finished.set(sequence);
        let released: Vec<Notify<()>> = {
            let mut waiters = self.waiters.borrow_mut();
            let (released, kept): (Vec<_>, Vec<_>) =
                waiters.drain(..).partition(|(after, _)| *after < sequence);
            *waiters = kept;
            released.into_iter().map(|(_, notify)| notify).collect()
        };
        for notify in released {
            notify.settle(());
        }
    }

    pub async fn when_flushed(&self, after: u64) {
        if self.finished.get() > after {
            return;
        }
        let notify = Notify::new();
        self.waiters.borrow_mut().push((after, notify.clone()));
        notify.wait().await;
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::task::Executor;

    #[test]
    fn a_waiter_is_released_only_by_a_flush_that_started_after_its_mark() {
        let tracker = Rc::new(FlushTracker::default());
        let executor = Executor::default();
        let released = Rc::new(Cell::new(false));
        let mark = tracker.started();
        let (watch, flag) = (Rc::clone(&tracker), Rc::clone(&released));
        executor.spawn(async move {
            watch.when_flushed(mark).await;
            flag.set(true);
        });
        let before = tracker.begin();
        executor.run();
        assert!(!released.get());
        let after = tracker.begin();
        tracker.done(after);
        executor.run();
        assert!(released.get());
        tracker.done(before);
        assert_eq!(tracker.finished.get(), after);
    }

    #[test]
    fn nothing_to_wait_for_when_the_mark_is_already_behind_a_finished_flush() {
        let tracker = Rc::new(FlushTracker::default());
        let executor = Executor::default();
        let first = tracker.begin();
        tracker.done(first);
        let released = Rc::new(Cell::new(false));
        let (watch, flag) = (Rc::clone(&tracker), Rc::clone(&released));
        executor.spawn(async move {
            watch.when_flushed(0).await;
            flag.set(true);
        });
        executor.run();
        assert!(released.get());
    }
}
