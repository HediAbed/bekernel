use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

#[derive(Debug, Default)]
struct Line {
    next: u64,
    serving: u64,
    wakers: Vec<Waker>,
}

impl Line {
    const fn busy(&self) -> bool {
        self.next > self.serving
    }
}

#[derive(Debug, Clone, Default)]
pub struct Locks(Rc<RefCell<HashMap<u64, Line>>>);

#[derive(Debug)]
pub struct Guard {
    locks: Locks,
    key: u64,
}

#[derive(Debug)]
pub struct Acquire {
    locks: Locks,
    key: u64,
    ticket: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub struct Mark(Vec<(u64, u64)>);

#[derive(Debug)]
pub struct Drained {
    locks: Locks,
    mark: Mark,
}

impl Locks {
    #[must_use]
    pub fn acquire(&self, key: u64) -> Acquire {
        Acquire { locks: self.clone(), key, ticket: None }
    }

    #[must_use]
    pub fn is_locked(&self, key: u64) -> bool {
        self.0.borrow().get(&key).is_some_and(Line::busy)
    }

    #[must_use]
    pub fn is_idle(&self) -> bool {
        !self.0.borrow().values().any(Line::busy)
    }

    #[must_use]
    pub fn mark(&self) -> Mark {
        Mark(
            self.0
                .borrow()
                .iter()
                .filter(|(_, line)| line.busy())
                .map(|(key, line)| (*key, line.next))
                .collect(),
        )
    }

    #[must_use]
    pub fn drained(&self, mark: Mark) -> Drained {
        Drained { locks: self.clone(), mark }
    }

    fn release(&self, key: u64) {
        let wakers = {
            let mut lines = self.0.borrow_mut();
            let Some(line) = lines.get_mut(&key) else { return };
            line.serving += 1;
            std::mem::take(&mut line.wakers)
        };
        for waker in wakers {
            waker.wake();
        }
    }
}

impl Future for Acquire {
    type Output = Guard;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Guard> {
        let locks = self.locks.clone();
        let mut lines = locks.0.borrow_mut();
        let line = lines.entry(self.key).or_default();
        let ticket = if let Some(ticket) = self.ticket {
            ticket
        } else {
            let ticket = line.next;
            line.next += 1;
            self.ticket = Some(ticket);
            ticket
        };
        if line.serving == ticket {
            return Poll::Ready(Guard { locks: self.locks.clone(), key: self.key });
        }
        line.wakers.push(context.waker().clone());
        Poll::Pending
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.locks.release(self.key);
    }
}

impl Future for Drained {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        let mut lines = self.locks.0.borrow_mut();
        let mut waiting = false;
        for (key, upto) in &self.mark.0 {
            if let Some(line) = lines.get_mut(key)
                && line.serving < *upto
            {
                line.wakers.push(context.waker().clone());
                waiting = true;
            }
        }
        if waiting { Poll::Pending } else { Poll::Ready(()) }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;
    use crate::task::{Executor, oneshot};

    #[test]
    fn a_free_lock_is_taken_at_the_first_poll_and_freed_when_the_guard_drops() {
        let locks = Locks::default();
        let executor = Executor::default();
        let held = Rc::new(Cell::new(false));
        let (probe, flag) = (locks.clone(), Rc::clone(&held));
        executor.spawn(async move {
            let guard = probe.acquire(3).await;
            flag.set(probe.is_locked(3));
            drop(guard);
        });
        executor.run();
        assert!(held.get());
        assert!(!locks.is_locked(3));
        assert!(locks.is_idle());
    }

    #[test]
    fn waiters_on_one_key_are_served_in_the_order_they_asked_and_other_keys_do_not_wait() {
        let locks = Locks::default();
        let executor = Executor::default();
        let order = Rc::new(RefCell::new(Vec::new()));
        let (open, gate) = oneshot::<()>();
        let (first, log) = (locks.clone(), Rc::clone(&order));
        executor.spawn(async move {
            let _guard = first.acquire(1).await;
            gate.await;
            log.borrow_mut().push("first");
        });
        for name in ["second", "third"] {
            let (next, log) = (locks.clone(), Rc::clone(&order));
            executor.spawn(async move {
                let _guard = next.acquire(1).await;
                log.borrow_mut().push(name);
            });
        }
        let (other, log) = (locks.clone(), Rc::clone(&order));
        executor.spawn(async move {
            let _guard = other.acquire(2).await;
            log.borrow_mut().push("other key");
        });
        executor.run();
        assert_eq!(*order.borrow(), ["other key"]);
        open.send(());
        executor.run();
        assert_eq!(*order.borrow(), ["other key", "first", "second", "third"]);
        assert!(locks.is_idle());
    }

    #[test]
    fn a_drain_waits_only_for_what_was_asked_before_the_mark() {
        let locks = Locks::default();
        let executor = Executor::default();
        let (open, gate) = oneshot::<()>();
        let holder = locks.clone();
        executor.spawn(async move {
            let _guard = holder.acquire(1).await;
            gate.await;
        });
        executor.run();
        let (drained, flag) = (locks.drained(locks.mark()), Rc::new(Cell::new(false)));
        let seen = Rc::clone(&flag);
        executor.spawn(async move {
            drained.await;
            seen.set(true);
        });
        let (late, _held) = (locks.clone(), Rc::new(Cell::new(0)));
        executor.spawn(async move {
            let _guard = late.acquire(1).await;
            std::future::pending::<()>().await;
        });
        executor.run();
        assert!(!flag.get());
        open.send(());
        executor.run();
        assert!(flag.get());
        assert!(!locks.is_idle());
    }
}
