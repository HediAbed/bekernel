use std::fmt;
use std::thread;
use std::time::{Duration, Instant};

use crate::caps::Caps;
use crate::drive::{Activity, execute};
use crate::generate::program;
use crate::reduce::{Failure, reduce};
use crate::worlds::{NativeWorld, WasmWorld, engine};

const SEEDS_PER_CAPS: u64 = 1 << 32;
const MAX_WORKERS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Suite {
    pub programs_per_caps: u64,
    pub first: u64,
}

#[derive(Clone, Debug)]
pub struct Report {
    pub programs: u64,
    pub activity: Activity,
    pub by_caps: Vec<(Caps, Activity)>,
    pub elapsed: Duration,
}

#[derive(Debug)]
pub enum SuiteError {
    Host(wasmtime::Error),
    Mismatch(Box<Failure>),
}

impl fmt::Display for SuiteError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Host(error) => write!(formatter, "the wasm host failed: {error:#}"),
            Self::Mismatch(failure) => write!(formatter, "{failure}"),
        }
    }
}

impl std::error::Error for SuiteError {}

impl From<wasmtime::Error> for SuiteError {
    fn from(error: wasmtime::Error) -> Self {
        Self::Host(error)
    }
}

#[must_use]
pub const fn seed_of(caps_index: usize, number: u64) -> u64 {
    caps_index as u64 * SEEDS_PER_CAPS + number
}

pub fn run_caps(caps_index: usize, suite: &Suite) -> Result<(u64, Activity), SuiteError> {
    let caps = Caps::ALL[caps_index];
    let mut wasm = WasmWorld::new(&engine()?, caps)?;
    let mut native = NativeWorld::new();
    let mut total = Activity::default();
    for number in suite.first..suite.first + suite.programs_per_caps {
        let generated = program(seed_of(caps_index, number), caps);
        match execute(&mut native, &mut wasm, &generated) {
            Ok(activity) => total.add(activity),
            Err(mismatch) => {
                return Err(SuiteError::Mismatch(Box::new(reduce(&mut wasm, &generated, mismatch))));
            }
        }
    }
    Ok((suite.programs_per_caps, total))
}

pub fn run(suite: &Suite) -> Result<Report, SuiteError> {
    let start = Instant::now();
    let indices: Vec<usize> = (0..Caps::ALL.len()).collect();
    let mut results = Vec::new();
    for batch in indices.chunks(MAX_WORKERS) {
        results.extend(thread::scope(|scope| {
            let workers: Vec<_> =
                batch.iter().map(|&caps_index| scope.spawn(move || run_caps(caps_index, suite))).collect();
            workers
                .into_iter()
                .map(|worker| worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
                .collect::<Vec<_>>()
        }));
    }
    let mut programs = 0;
    let mut activity = Activity::default();
    let mut by_caps = Vec::new();
    for (caps, result) in Caps::ALL.into_iter().zip(results) {
        let (count, part) = result?;
        programs += count;
        by_caps.push((caps, part.clone()));
        activity.add(part);
    }
    Ok(Report { programs, activity, by_caps, elapsed: start.elapsed() })
}
