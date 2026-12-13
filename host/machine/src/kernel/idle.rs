use device_wasi::{PollStart, status};
use host_browser::{Event, Handle, abi, suspend_forever, suspend_with};
use host_core::{IDLE_WATCH_LIMIT_MS, plan_idle};

use super::Kernel;

const SHORT_WAIT_WORD_BYTES: usize = 4;

#[derive(Debug, Clone, Copy)]
pub struct Idle {
    pub ticket: u32,
    pub promise: Handle,
    pub timer: Option<u32>,
}

impl Kernel {
    pub fn poll_oneoff(&self, subscriptions: u32, events: u32, count: u32, count_at: u32) -> i32 {
        if self.is_over() {
            return suspend_forever();
        }
        let started = self.call_wasi(|wasi, platform| {
            let start = wasi.poll_begin(platform, subscriptions, events, count, count_at)?;
            platform.reuse_clock();
            let wait = wasi.poll_wait_ms(platform).unwrap_or(f64::INFINITY);
            Ok((start, wait))
        });
        let (start, wait) = match started {
            Err(error) => return answer(status(Err(error))),
            Ok(started) => started,
        };
        match start {
            PollStart::Answered => return answer(status(Ok(()))),
            PollStart::Waiting => {}
        }
        if self.poller_idle() {
            return self.complete_poll();
        }
        self.idles.set(self.idles.get() + 1);
        self.start_idle(wait)
    }

    fn poller_idle(&self) -> bool {
        self.poller().is_some_and(|poller| poller.idle())
    }

    fn complete_poll(&self) -> i32 {
        answer(self.wasi_status(|wasi, platform| wasi.poll_complete(platform)))
    }

    fn start_idle(&self, wait: f64) -> i32 {
        let promise = abi::new_promise();
        let ticket = self.tickets.get().wrapping_add(1);
        self.tickets.set(ticket);
        let plan = plan_idle(wait, !self.session.borrow().secondaries.is_empty());
        let timer = plan.timer_ms.map(|milliseconds| abi::start_timer(milliseconds, self.tags.timer, ticket));
        if let Some(milliseconds) = plan.short_wait_ms {
            self.short_wait(milliseconds, ticket);
        }
        if plan.watch_irq {
            self.watch_irq();
        }
        *self.idle.borrow_mut() = Some(Idle { ticket, promise, timer });
        suspend_with(promise)
    }

    fn can_wait_async(&self) -> bool {
        let known = self.wait_async.get().unwrap_or_else(abi::has_wait_async);
        self.wait_async.set(Some(known));
        known
    }

    fn short_wait(&self, milliseconds: f64, ticket: u32) {
        if !self.can_wait_async() {
            return;
        }
        let word = *self
            .session
            .borrow_mut()
            .short_word
            .get_or_insert_with(|| abi::new_shared_buffer(SHORT_WAIT_WORD_BYTES));
        abi::wait_word_async(word, 0, 0, milliseconds, self.tags.idle, ticket);
    }

    fn watch_irq(&self) {
        let (watching, word) = {
            let session = self.session.borrow();
            (session.watching, session.irq_word)
        };
        if watching {
            return;
        }
        if let (Some(word), true) = (word, self.can_wait_async()) {
            self.session.borrow_mut().watching = true;
            abi::wait_word_async(
                self.platform.guest_memory(),
                word,
                0,
                IDLE_WATCH_LIMIT_MS,
                self.tags.watch,
                0,
            );
        }
    }

    pub fn on_watch_event(&self, _: Event) {
        self.session.borrow_mut().watching = false;
        self.wake();
    }

    pub fn finish_idle(&self, idle: Idle) {
        if let Some(timer) = idle.timer {
            abi::clear_timer(timer);
        }
        if let Some(poller) = self.poller() {
            poller.awake();
        }
        if !self.is_over() {
            let status = self.complete_poll();
            abi::resolve_promise(idle.promise, status);
        }
    }

    pub fn on_timer_event(&self, event: Event) {
        let fired = {
            let mut idle = self.idle.borrow_mut();
            match idle.as_ref() {
                Some(current) if current.ticket == event.extra => idle.take(),
                _ => None,
            }
        };
        if let Some(idle) = fired {
            self.finish_idle(Idle { timer: None, ..idle });
        }
    }

    pub fn on_idle_event(&self, event: Event) {
        let current = self.idle.borrow().is_some_and(|idle| idle.ticket == event.extra);
        if current {
            self.wake();
        }
    }
}

fn answer(code: u32) -> i32 {
    i32::try_from(code).unwrap_or(i32::MAX)
}
