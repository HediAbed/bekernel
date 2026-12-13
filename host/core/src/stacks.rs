use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use crate::Handle;

pub type Task = i64;

pub trait StackHost {
    fn pending(&self) -> Handle;
    fn dropped(&self) -> Handle;
    fn resume(&self, parked: Handle, previous: Task);
    fn reject_dropped(&self, parked: Handle);
    fn discard(&self, parked: Handle);
    fn fork_later(&self, previous: Task, next: Task);
    fn unknown_task(&self, next: Task);
    fn yield_turn(&self) -> Handle;
    fn close(&self);
}

#[derive(Debug)]
pub struct Stacks<H> {
    host: H,
    parked: RefCell<HashMap<Task, Handle>>,
    closed: Cell<bool>,
    switches: Cell<u64>,
    yields: Cell<u64>,
}

impl<H: StackHost> Stacks<H> {
    pub fn new(host: H) -> Self {
        Self {
            host,
            parked: RefCell::new(HashMap::new()),
            closed: Cell::new(false),
            switches: Cell::new(0),
            yields: Cell::new(0),
        }
    }

    pub fn switch_to(&self, previous: Task, next: Task, is_new: bool, previous_dead: bool) -> Handle {
        if self.closed.get() {
            return self.host.pending();
        }
        self.switches.set(self.switches.get() + 1);
        let waiting = if previous_dead { self.host.dropped() } else { self.park(previous) };
        if is_new {
            self.drop_task(next);
            self.host.fork_later(previous, next);
            return waiting;
        }
        match self.parked.borrow_mut().remove(&next) {
            Some(resumer) => self.host.resume(resumer, previous),
            None => self.host.unknown_task(next),
        }
        waiting
    }

    pub fn yield_now(&self) -> Handle {
        if self.closed.get() {
            return self.host.pending();
        }
        self.yields.set(self.yields.get() + 1);
        self.host.yield_turn()
    }

    pub fn drop_task(&self, task: Task) {
        if let Some(resumer) = self.parked.borrow_mut().remove(&task) {
            self.host.reject_dropped(resumer);
        }
    }

    pub fn close(&self) {
        self.closed.set(true);
        self.host.close();
    }

    pub fn activity(&self) -> u64 {
        self.switches.get() + self.yields.get()
    }

    fn park(&self, task: Task) -> Handle {
        let parked = self.host.pending();
        if let Some(replaced) = self.parked.borrow_mut().insert(task, parked) {
            self.host.discard(replaced);
        }
        parked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST_PARKED: u32 = 100;
    const DROPPED: u32 = 900;
    const TURN: u32 = 800;

    #[derive(Debug, Default)]
    struct Recorder {
        events: RefCell<Vec<String>>,
        created: Cell<u32>,
    }

    impl StackHost for &Recorder {
        fn pending(&self) -> Handle {
            self.created.set(self.created.get() + 1);
            Handle::new(FIRST_PARKED + self.created.get() - 1)
        }

        fn dropped(&self) -> Handle {
            Handle::new(DROPPED)
        }

        fn resume(&self, parked: Handle, previous: Task) {
            self.events.borrow_mut().push(format!("resume {} with {previous}", parked.raw()));
        }

        fn reject_dropped(&self, parked: Handle) {
            self.events.borrow_mut().push(format!("reject {}", parked.raw()));
        }

        fn discard(&self, parked: Handle) {
            self.events.borrow_mut().push(format!("discard {}", parked.raw()));
        }

        fn fork_later(&self, previous: Task, next: Task) {
            self.events.borrow_mut().push(format!("fork {previous} {next}"));
        }

        fn unknown_task(&self, next: Task) {
            self.events.borrow_mut().push(format!("unknown {next}"));
        }

        fn yield_turn(&self) -> Handle {
            Handle::new(TURN)
        }

        fn close(&self) {
            self.events.borrow_mut().push("close".to_owned());
        }
    }

    fn events(recorder: &Recorder) -> Vec<String> {
        recorder.events.borrow().clone()
    }

    #[test]
    fn a_switch_to_a_task_that_was_never_parked_reports_it_and_still_parks_the_caller() {
        let recorder = Recorder::default();
        let stacks = Stacks::new(&recorder);
        assert_eq!(stacks.switch_to(1, 2, false, false), Handle::new(FIRST_PARKED));
        assert_eq!(events(&recorder), vec!["unknown 2"]);
    }

    #[test]
    fn a_switch_to_a_parked_task_resumes_it_with_the_task_that_switched() {
        let recorder = Recorder::default();
        let stacks = Stacks::new(&recorder);
        stacks.switch_to(2, 9, false, false);
        let waiting = stacks.switch_to(1, 2, false, false);
        assert_eq!(waiting, Handle::new(FIRST_PARKED + 1));
        assert_eq!(events(&recorder), vec!["unknown 9", "resume 100 with 1"]);
    }

    #[test]
    fn a_new_task_drops_a_parked_one_with_its_number_and_is_forked_later() {
        let recorder = Recorder::default();
        let stacks = Stacks::new(&recorder);
        stacks.switch_to(3, 9, false, false);
        stacks.switch_to(1, 3, true, false);
        assert_eq!(events(&recorder), vec!["unknown 9", "reject 100", "fork 1 3"]);
    }

    #[test]
    fn a_task_that_ended_is_answered_with_a_dropped_stack_and_is_not_parked() {
        let recorder = Recorder::default();
        let stacks = Stacks::new(&recorder);
        assert_eq!(stacks.switch_to(1, 2, false, true), Handle::new(DROPPED));
        stacks.switch_to(2, 1, false, false);
        assert_eq!(events(&recorder), vec!["unknown 2", "unknown 1"]);
    }

    #[test]
    fn parking_a_task_again_discards_the_earlier_resumer() {
        let recorder = Recorder::default();
        let stacks = Stacks::new(&recorder);
        stacks.switch_to(1, 8, false, false);
        stacks.switch_to(1, 9, false, false);
        assert_eq!(events(&recorder), vec!["unknown 8", "discard 100", "unknown 9"]);
    }

    #[test]
    fn nothing_moves_after_the_stacks_are_closed() {
        let recorder = Recorder::default();
        let stacks = Stacks::new(&recorder);
        stacks.close();
        stacks.switch_to(1, 2, true, false);
        stacks.yield_now();
        assert_eq!(events(&recorder), vec!["close"]);
        assert_eq!(stacks.activity(), 0);
    }

    #[test]
    fn the_activity_counts_every_switch_and_every_yield() {
        let recorder = Recorder::default();
        let stacks = Stacks::new(&recorder);
        stacks.switch_to(1, 2, false, false);
        stacks.yield_now();
        stacks.yield_now();
        assert_eq!(stacks.activity(), 3);
    }

    #[test]
    fn dropping_a_task_rejects_its_resumer_once() {
        let recorder = Recorder::default();
        let stacks = Stacks::new(&recorder);
        stacks.switch_to(4, 9, false, false);
        stacks.drop_task(4);
        stacks.drop_task(4);
        assert_eq!(events(&recorder), vec!["unknown 9", "reject 100"]);
    }
}
