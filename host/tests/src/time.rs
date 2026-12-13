use std::cell::Cell;
use std::rc::Rc;

use host_browser::abi;
use host_browser::request;

use crate::harness::{Case, Run, Verdict, asynchronous, ensure, ensure_eq, sync};

const TOKEN: u32 = 7;
const SHORT_MS: f64 = 1.0;
const LONG_MS: f64 = 40.0;
const WAIT_MS: f64 = 120.0;
const RANDOM_BYTES: usize = 64;
const CLOCK_SLACK_MS: f64 = 5_000.0;

pub fn cases() -> Vec<Case> {
    vec![
        sync(
            "reads a wall clock near the system time and a monotonic clock that does not go back",
            reads_clocks,
        ),
        sync("fills memory with random bytes that are not all alike", fills_random),
        asynchronous("starts a timer that reports its token", timer_reports_its_token),
        asynchronous("does not fire a timer that was cleared", cleared_timer_stays_silent),
    ]
}

fn reads_clocks() -> Verdict {
    let (first, second) = (abi::monotonic(), abi::monotonic());
    ensure(second >= first, || format!("the monotonic clock went from {first} to {second}"))?;
    ensure(abi::now() > CLOCK_SLACK_MS, || "the wall clock is near zero".to_owned())
}

fn fills_random() -> Verdict {
    let mut bytes = [0_u8; RANDOM_BYTES];
    abi::fill_random(&mut bytes);
    ensure(bytes.iter().any(|byte| *byte != bytes[0]), || "all random bytes are alike".to_owned())
}

fn timer_reports_its_token() -> Run {
    Box::pin(async {
        let (tag, fired) = request(|event| event.extra);
        abi::schedule(SHORT_MS, tag, TOKEN);
        ensure_eq(&fired.await, &TOKEN, "the token the timer reported")
    })
}

fn cleared_timer_stays_silent() -> Run {
    Box::pin(async {
        let fires = Rc::new(Cell::new(0_u32));
        let counted = Rc::clone(&fires);
        let tag = host_browser::on(move |_| counted.set(counted.get() + 1));
        let timer = abi::start_timer(LONG_MS, tag, 0);
        abi::clear_timer(timer);
        let (later, waited) = request(|_| ());
        abi::schedule(WAIT_MS, later, 0);
        waited.await;
        ensure_eq(&fires.get(), &0, "how often the cleared timer fired")
    })
}
