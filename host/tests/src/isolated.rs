use host_browser::js::{self, ATTACHMENT, Arg, GLOBAL, Js, LOADER_URL};
use host_browser::{abi, request};

use crate::harness::{Verdict, cases, run};

const ENTRY: &str = "start.js?host=tests.wasm&init=message";
const WORKER_NAME: &str = "bekernel-test";
const INIT: &str = "init";
const CASE: &str = "case";
const PASSED: &str = "passed";
const MESSAGE: &str = "message";
const DATA: &str = "data";
const ERROR_EVENT: &str = "error";
const MESSAGE_ERROR_EVENT: &str = "messageerror";
const ADD_LISTENER: &str = "addEventListener";
const POST_MESSAGE: &str = "postMessage";
const TERMINATE: &str = "terminate";
const HREF: &str = "href";
const TYPE: &str = "type";
const MODULE: &str = "module";
const NAME: &str = "name";
const URL: &str = "URL";
const WORKER: &str = "Worker";
const CASE_DEADLINE_MS: f64 = 60_000.0;
const MESSAGE_TOKEN: u32 = 0;
const TIMEOUT_TOKEN: u32 = 1;

fn text_of(error: &js::Value) -> String {
    error.text()
}

pub fn assigned_case() -> Option<usize> {
    let init = ATTACHMENT.get(INIT).ok()?;
    if init.is_undefined() {
        return None;
    }
    let index = init.get(CASE).ok()?.number();
    device_kit::number::exact_u64(index).and_then(|index| usize::try_from(index).ok())
}

pub async fn run_assigned(index: usize) {
    let verdict = match cases().get(index) {
        Some(case) => run(case).await,
        None => Err(format!("the worker was asked for case {index} and there is none")),
    };
    if let Err(error) = report(&verdict) {
        abi::write_console(abi::ConsoleLevel::Error, &error);
    }
}

fn report(verdict: &Verdict) -> Result<(), String> {
    let record = js::object().map_err(|error| text_of(&error))?;
    record.set(PASSED, verdict.is_ok()).map_err(|error| text_of(&error))?;
    record
        .set(MESSAGE, verdict.clone().err().unwrap_or_default().as_str())
        .map_err(|error| text_of(&error))?;
    GLOBAL.call(POST_MESSAGE, &[Arg::from(&record)]).map(drop).map_err(|error| text_of(&error))
}

fn verdict_of(event: host_browser::Event) -> Verdict {
    if event.failed {
        let reason = event.value().get(MESSAGE).map_or_else(|_| String::new(), |message| message.text());
        return Err(format!("the worker failed: {reason}"));
    }
    if event.extra == TIMEOUT_TOKEN {
        return Err("the worker did not report in time".to_owned());
    }
    let data = event.value().get(DATA).map_err(|error| text_of(&error))?;
    let passed = data.get(PASSED).map_err(|error| text_of(&error))?.truthy();
    let message = data.get(MESSAGE).map_err(|error| text_of(&error))?.text();
    if passed { Ok(()) } else { Err(message) }
}

fn start(index: usize) -> Result<(js::Value, u32, host_core::Completion<Verdict>), String> {
    let place = |error: js::Value| text_of(&error);
    let url = js::construct_global(URL, &[Arg::from(ENTRY), Arg::Handle(LOADER_URL)]).map_err(place)?;
    let address = url.get(HREF).map_err(place)?;
    let options = js::object().map_err(place)?;
    options.set(TYPE, MODULE).map_err(place)?;
    options.set(NAME, WORKER_NAME).map_err(place)?;
    let worker = js::construct_fresh(WORKER, &[Arg::from(&address), Arg::from(&options)]).map_err(place)?;
    let (tag, verdict) = request(verdict_of);
    let heard = js::callback(tag, false, MESSAGE_TOKEN);
    let failed = js::callback(tag, true, MESSAGE_TOKEN);
    worker.call(ADD_LISTENER, &[Arg::from(DATA_EVENT), Arg::from(&heard)]).map_err(place)?;
    worker.call(ADD_LISTENER, &[Arg::from(ERROR_EVENT), Arg::from(&failed)]).map_err(place)?;
    worker.call(ADD_LISTENER, &[Arg::from(MESSAGE_ERROR_EVENT), Arg::from(&failed)]).map_err(place)?;
    let timer = abi::start_timer(CASE_DEADLINE_MS, tag, TIMEOUT_TOKEN);
    let order = js::object().map_err(place)?;
    order.set(CASE, index).map_err(place)?;
    worker.call(POST_MESSAGE, &[Arg::from(&order)]).map_err(place)?;
    Ok((worker, timer, verdict))
}

const DATA_EVENT: &str = "message";

pub async fn run_in_worker(index: usize) -> Verdict {
    let (worker, timer, verdict) = start(index)?;
    let result = verdict.await;
    abi::clear_timer(timer);
    let _ = worker.call(TERMINATE, &[]);
    result
}
