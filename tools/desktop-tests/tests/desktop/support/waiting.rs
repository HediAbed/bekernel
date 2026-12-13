use std::thread;
use std::time::{Duration, Instant};

use super::failure::{Outcome, fail};

pub const POLL_INTERVAL: Duration = Duration::from_secs(1);

pub fn wait_for<T>(
    what: &str,
    timeout: Duration,
    mut probe: impl FnMut() -> Outcome<Option<T>>,
) -> Outcome<T> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(value) = probe()? {
            return Ok(value);
        }
        thread::sleep(POLL_INTERVAL);
    }
    fail(format!("{what}: not within {} ms", timeout.as_millis()))
}
