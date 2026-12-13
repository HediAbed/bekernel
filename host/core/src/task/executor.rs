use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Wake, Waker};

type Task = Pin<Box<dyn Future<Output = ()>>>;

#[derive(Debug, Default)]
struct ReadyQueue(Mutex<VecDeque<usize>>);

impl ReadyQueue {
    fn push(&self, id: usize) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push_back(id);
    }

    fn pop(&self) -> Option<usize> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).pop_front()
    }
}

#[derive(Debug)]
struct Wakeup {
    id: usize,
    queue: Arc<ReadyQueue>,
}

impl Wake for Wakeup {
    fn wake(self: Arc<Self>) {
        self.queue.push(self.id);
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.queue.push(self.id);
    }
}

struct Slot {
    task: Option<Task>,
    waker: Waker,
}

impl std::fmt::Debug for Slot {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Slot").field("running", &self.task.is_some()).finish_non_exhaustive()
    }
}

#[derive(Debug, Default)]
struct Inner {
    slots: RefCell<Vec<Option<Slot>>>,
    free: RefCell<Vec<usize>>,
    queue: Arc<ReadyQueue>,
    running: Cell<bool>,
}

#[derive(Debug, Clone, Default)]
pub struct Executor(Rc<Inner>);

impl Executor {
    pub fn spawn(&self, future: impl Future<Output = ()> + 'static) {
        let inner = &self.0;
        let id = inner.free.borrow_mut().pop().unwrap_or_else(|| {
            let mut slots = inner.slots.borrow_mut();
            slots.push(None);
            slots.len() - 1
        });
        let waker = Waker::from(Arc::new(Wakeup { id, queue: Arc::clone(&inner.queue) }));
        inner.slots.borrow_mut()[id] = Some(Slot { task: Some(Box::pin(future)), waker });
        inner.queue.push(id);
    }

    pub fn run(&self) {
        if self.0.running.replace(true) {
            return;
        }
        while let Some(id) = self.0.queue.pop() {
            self.poll(id);
        }
        self.0.running.set(false);
    }

    fn poll(&self, id: usize) {
        let taken = self
            .0
            .slots
            .borrow_mut()
            .get_mut(id)
            .and_then(Option::as_mut)
            .and_then(|slot| slot.task.take().map(|task| (task, slot.waker.clone())));
        let Some((mut task, waker)) = taken else { return };
        match task.as_mut().poll(&mut Context::from_waker(&waker)) {
            Poll::Ready(()) => {
                self.0.slots.borrow_mut()[id] = None;
                self.0.free.borrow_mut().push(id);
            }
            Poll::Pending => {
                if let Some(slot) = self.0.slots.borrow_mut()[id].as_mut() {
                    slot.task = Some(task);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::oneshot;

    #[test]
    fn a_task_that_needs_no_waiting_finishes_inside_run() {
        let executor = Executor::default();
        let done = Rc::new(Cell::new(false));
        let flag = Rc::clone(&done);
        executor.spawn(async move { flag.set(true) });
        assert!(!done.get());
        executor.run();
        assert!(done.get());
    }

    #[test]
    fn a_waiting_task_resumes_when_its_completion_arrives() {
        let executor = Executor::default();
        let (sender, completion) = oneshot();
        let seen = Rc::new(Cell::new(0));
        let target = Rc::clone(&seen);
        executor.spawn(async move { target.set(completion.await) });
        executor.run();
        assert_eq!(seen.get(), 0);
        sender.send(9);
        executor.run();
        assert_eq!(seen.get(), 9);
    }

    #[test]
    fn a_task_spawned_by_a_task_runs_in_the_same_pass_and_slots_are_reused() {
        let executor = Executor::default();
        let order = Rc::new(RefCell::new(Vec::new()));
        let inner = executor.clone();
        let log = Rc::clone(&order);
        executor.spawn(async move {
            log.borrow_mut().push("outer");
            let nested = Rc::clone(&log);
            inner.spawn(async move { nested.borrow_mut().push("inner") });
        });
        executor.run();
        assert_eq!(*order.borrow(), ["outer", "inner"]);
        executor.spawn(async {});
        executor.run();
        assert_eq!(executor.0.slots.borrow().len(), 2);
    }
}
