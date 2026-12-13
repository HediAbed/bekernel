use std::future::Future;
use std::pin::Pin;

use host_browser::executor;
use host_browser::js::{self, Js};
use serde_json::json;

use crate::{
    adapters, atomics, blocks, bridges, buffers, cpus, dom, engine, errors, glue, handles, http, isolated,
    kernels, linking, objects, opfs, pages, screens, time, workers,
};

const RESULTS: &str = "hostTestResults";

pub type Verdict = Result<(), String>;
pub type Run = Pin<Box<dyn Future<Output = Verdict>>>;

pub enum Body {
    Sync(fn() -> Verdict),
    Async(fn() -> Run),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Page,
    Worker,
}

pub struct Case {
    pub name: &'static str,
    pub body: Body,
    pub place: Place,
}

#[must_use]
pub const fn sync(name: &'static str, body: fn() -> Verdict) -> Case {
    Case { name, body: Body::Sync(body), place: Place::Page }
}

#[must_use]
pub const fn asynchronous(name: &'static str, body: fn() -> Run) -> Case {
    Case { name, body: Body::Async(body), place: Place::Page }
}

#[must_use]
pub const fn in_worker(case: Case) -> Case {
    Case { place: Place::Worker, ..case }
}

pub fn ensure(condition: bool, message: impl FnOnce() -> String) -> Verdict {
    if condition { Ok(()) } else { Err(message()) }
}

pub fn ensure_eq<T: PartialEq + std::fmt::Debug>(found: &T, wanted: &T, what: &str) -> Verdict {
    ensure(found == wanted, || format!("{what}: found {found:?}, wanted {wanted:?}"))
}

pub fn cases() -> Vec<Case> {
    [
        buffers::cases(),
        atomics::cases(),
        errors::cases(),
        handles::cases(),
        objects::cases(),
        time::cases(),
        dom::cases(),
        engine::cases(),
        http::cases(),
        linking::cases(),
        kernels::cases(),
        cpus::cases(),
        workers::cases(),
        bridges::cases(),
        opfs::cases(),
        blocks::cases(),
        glue::cases(),
        adapters::cases(),
        pages::cases(),
        screens::cases(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub async fn run(case: &Case) -> Verdict {
    match case.body {
        Body::Sync(body) => body(),
        Body::Async(body) => body().await,
    }
}

async fn run_all() {
    let mut results = Vec::new();
    for (index, case) in cases().iter().enumerate() {
        let verdict = match case.place {
            Place::Page => run(case).await,
            Place::Worker => isolated::run_in_worker(index).await,
        };
        results.push(json!({
            "name": case.name,
            "passed": verdict.is_ok(),
            "message": verdict.err().unwrap_or_default(),
        }));
    }
    let report = js::text(&serde_json::Value::Array(results).to_string());
    let _ = js::GLOBAL.set(RESULTS, &report);
}

pub fn start() {
    match isolated::assigned_case() {
        Some(index) => executor().spawn(isolated::run_assigned(index)),
        None => executor().spawn(run_all()),
    }
    executor().run();
}
