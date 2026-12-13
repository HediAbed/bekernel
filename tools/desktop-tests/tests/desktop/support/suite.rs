use std::io::{self, Write};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use vm_host::{Guest, StopHandle};

use super::failure::{Failure, Outcome};

pub const SUITE_LIMIT: Duration = Duration::from_mins(10);

#[derive(Debug, Clone, Default)]
pub struct Stops(Arc<Mutex<Vec<StopHandle>>>);

impl Stops {
    pub fn watch(&self, guest: &Guest) {
        self.handles().push(guest.stop_handle());
    }

    fn stop_all(&self) {
        for handle in self.handles().iter() {
            handle.stop();
        }
    }

    fn handles(&self) -> MutexGuard<'_, Vec<StopHandle>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Debug, Clone, Default)]
struct Progress(Arc<Mutex<Vec<String>>>);

impl Progress {
    fn record(&self, line: String) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push(line);
    }

    fn lines(&self) -> Vec<String> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

#[derive(Debug)]
struct Step {
    name: String,
    elapsed: Duration,
    failure: Option<Failure>,
}

#[derive(Debug)]
pub struct Steps {
    suite: &'static str,
    started: Instant,
    done: Vec<Step>,
    stops: Stops,
    progress: Progress,
}

pub fn say(line: &str) {
    let _ = writeln!(io::stdout(), "{line}");
}

impl Steps {
    pub fn step(&mut self, name: &str, run: impl FnOnce() -> Outcome) {
        let started = Instant::now();
        let failure = run().err();
        let elapsed = started.elapsed();
        let verdict =
            failure.as_ref().map_or_else(|| "ok".to_owned(), |failure| format!("FAILED: {failure}"));
        say(&format!("[{}] {name}: {verdict} ({} ms)", self.suite, elapsed.as_millis()));
        self.progress.record(format!("{name}: {}", failure.as_ref().map_or("ok", |_| "FAILED")));
        self.done.push(Step { name: name.to_owned(), elapsed, failure });
    }

    pub fn stops(&self) -> Stops {
        self.stops.clone()
    }

    pub fn reporter(&self) -> impl Fn(&str) + use<> {
        let suite = self.suite;
        move |line| say(&format!("[{suite}] {line}"))
    }

    fn failures(&self) -> Vec<String> {
        self.done
            .iter()
            .filter_map(|step| step.failure.as_ref().map(|failure| format!("{}: {failure}", step.name)))
            .collect()
    }

    fn summary(&self) -> String {
        let busy: Duration = self.done.iter().map(|step| step.elapsed).sum();
        format!(
            "{} steps, {} failed, {} ms in steps, {} ms in all",
            self.done.len(),
            self.failures().len(),
            busy.as_millis(),
            self.started.elapsed().as_millis()
        )
    }
}

fn run_body(
    suite: &'static str,
    machines: Stops,
    progress: Progress,
    body: impl FnOnce(&mut Steps) -> Outcome,
) -> Result<Steps, String> {
    let mut steps = Steps { suite, started: Instant::now(), done: Vec::new(), stops: machines, progress };
    match body(&mut steps) {
        Ok(()) => Ok(steps),
        Err(failure) => {
            let failures = steps.failures();
            let earlier =
                if failures.is_empty() { "no step had failed".to_owned() } else { failures.join("; ") };
            Err(format!("the suite could not run: {failure} ({}; {earlier})", steps.summary()))
        }
    }
}

fn timeout_message(suite: &str, limit: Duration, progress: &Progress) -> String {
    let lines = progress.lines();
    let finished = if lines.is_empty() { "none".to_owned() } else { lines.join(", ") };
    format!("{suite}: the suite did not finish within {} ms; steps finished: {finished}", limit.as_millis())
}

pub fn run_suite(
    suite: &'static str,
    body: impl FnOnce(&mut Steps) -> Outcome + Send + 'static,
) -> Result<(), String> {
    run_suite_within(suite, SUITE_LIMIT, body)
}

fn run_suite_within(
    suite: &'static str,
    limit: Duration,
    body: impl FnOnce(&mut Steps) -> Outcome + Send + 'static,
) -> Result<(), String> {
    let (done, finished) = channel();
    let (machines, progress) = (Stops::default(), Progress::default());
    let (suite_machines, suite_progress) = (machines.clone(), progress.clone());
    thread::Builder::new()
        .name(suite.to_owned())
        .spawn(move || {
            let _ = done.send(run_body(suite, suite_machines, suite_progress, body));
        })
        .map_err(|error| format!("{suite}: the suite could not start a thread: {error}"))?;
    match finished.recv_timeout(limit) {
        Ok(Ok(ran)) => {
            say(&format!("[{suite}] {}", ran.summary()));
            let failures = ran.failures();
            if failures.is_empty() { Ok(()) } else { Err(format!("{suite}: {}", failures.join("; "))) }
        }
        Ok(Err(message)) => Err(format!("{suite}: {message}")),
        Err(RecvTimeoutError::Timeout) => {
            machines.stop_all();
            Err(timeout_message(suite, limit, &progress))
        }
        Err(RecvTimeoutError::Disconnected) => {
            Err(format!("{suite}: the suite thread died without a result"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHORT_LIMIT: Duration = Duration::from_millis(300);
    const OVERLONG: Duration = Duration::from_secs(5);

    #[test]
    fn a_suite_that_outlives_its_limit_reports_the_steps_it_finished() {
        let started = Instant::now();
        let result = run_suite_within("slow", SHORT_LIMIT, |steps| {
            steps.step("quick", || Ok(()));
            steps.step("broken", || Err(Failure("no".to_owned())));
            thread::sleep(OVERLONG);
            Ok(())
        });
        let message = result.unwrap_err();
        assert!(message.contains("steps finished: quick: ok, broken: FAILED"), "{message}");
        assert!(started.elapsed() < OVERLONG);
    }

    #[test]
    fn a_suite_that_cannot_run_names_the_steps_that_failed_before_it() {
        let result = run_suite_within("broken", OVERLONG, |steps| {
            steps.step("first", || Err(Failure("it broke".to_owned())));
            Err(Failure("the machine is gone".to_owned()))
        });
        let message = result.unwrap_err();
        assert!(message.contains("the machine is gone") && message.contains("first: it broke"), "{message}");
    }
}
