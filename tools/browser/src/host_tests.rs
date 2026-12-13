use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::chrome::{Chrome, View};
use crate::error::{BrowserError, Outcome};
use crate::report::Report;
use crate::screen::until;
use crate::server::serve_site;
use crate::targets::Targets;

const VIEW: View = View { width: 1280, height: 720 };
const RUST_PAGE: &str = "harness/rust.html";
const RUST_TESTS_FILE: &str = "host/tests.wasm";
const RUST_RESULTS: &str = "globalThis.hostTestResults ?? null";
const RUN_DEADLINE: Duration = Duration::from_secs(120);
const PAGE_POLL: Duration = Duration::from_millis(20);
const LINE_END: &str = "\n";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestResult {
    pub name: String,
    pub passed: bool,
    pub message: String,
}

fn results_of(reply: &Value) -> Outcome<Vec<TestResult>> {
    let entries = reply
        .as_array()
        .ok_or_else(|| BrowserError::Protocol(format!("the harness answered {reply} instead of a list")))?;
    entries
        .iter()
        .map(|entry| {
            let text = |field: &str| entry.get(field).and_then(Value::as_str).unwrap_or_default().to_owned();
            let passed = entry
                .get("passed")
                .and_then(Value::as_bool)
                .ok_or_else(|| BrowserError::Protocol(format!("a test result has no verdict: {entry}")))?;
            Ok(TestResult { name: text("name"), passed, message: text("message") })
        })
        .collect()
}

fn run_rust_tests(chrome: &Chrome, url: &str) -> Outcome<Vec<TestResult>> {
    let tab = chrome.open()?;
    tab.send("Page.navigate", json!({ "url": format!("{url}{RUST_PAGE}") }))?;
    let mut text = String::new();
    let waited = until(
        || {
            tab.evaluate(RUST_RESULTS)?.as_str().unwrap_or_default().clone_into(&mut text);
            Ok(!text.is_empty())
        },
        RUN_DEADLINE,
        PAGE_POLL,
        "the Rust tests never reported",
    );
    let _ = tab.close();
    waited?;
    let reply: Value =
        serde_json::from_str(&text).map_err(|error| BrowserError::Protocol(error.to_string()))?;
    results_of(&reply)
}

fn settled(outcome: Outcome<Vec<TestResult>>) -> Vec<TestResult> {
    match outcome {
        Ok(found) if found.is_empty() => {
            vec![TestResult {
                name: RUST_TESTS_FILE.to_owned(),
                passed: false,
                message: "no test registered".to_owned(),
            }]
        }
        Ok(found) => found,
        Err(error) => {
            vec![TestResult { name: RUST_TESTS_FILE.to_owned(), passed: false, message: error.to_string() }]
        }
    }
}

fn summarize(results: &[TestResult], elapsed: Duration) -> String {
    let passed = results.iter().filter(|result| result.passed).count();
    let lines = [
        format!("{RUST_TESTS_FILE}: {passed} of {} tests passed", results.len()),
        format!("{passed} of {} tests passed in {} ms", results.len(), elapsed.as_millis()),
    ];
    lines.join(LINE_END)
}

pub fn report_of(results: &[TestResult], elapsed: Duration) -> Report {
    let problems = results
        .iter()
        .filter(|result| !result.passed)
        .map(|result| format!("{RUST_TESTS_FILE}: {}: {}", result.name, result.message))
        .collect();
    Report { problems, summary: summarize(results, elapsed) }
}

pub fn run_host_tests(run: &Targets) -> Outcome<Report> {
    let started = Instant::now();
    let served = serve_site(&run.server, &run.site, &run.layers, &format!("/{RUST_PAGE}"))?;
    let chrome = Chrome::launch(&run.browser, VIEW)?;
    let results = settled(run_rust_tests(&chrome, &served.url));
    chrome.close();
    Ok(report_of(&results, started.elapsed()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(name: &str, passed: bool) -> TestResult {
        TestResult { name: name.to_owned(), passed, message: "it broke".to_owned() }
    }

    #[test]
    fn a_failed_test_is_a_problem_named_by_its_file_and_its_title() {
        let results = [result("works", true), result("breaks", false)];
        let report = report_of(&results, Duration::from_millis(5));
        assert_eq!(report.problems, vec![format!("{RUST_TESTS_FILE}: breaks: it broke")]);
        assert!(report.summary.contains("1 of 2 tests passed in 5 ms"), "{}", report.summary);
    }

    #[test]
    fn a_run_that_registered_no_test_fails() {
        let found = settled(Ok(Vec::new()));
        assert_eq!(found.len(), 1);
        assert!(!found[0].passed);
        assert_eq!(found[0].message, "no test registered");
    }

    #[test]
    fn a_run_the_browser_could_not_finish_fails_with_the_reason() {
        let broken = settled(Err(BrowserError::CallTimedOut { method: "Runtime.evaluate".to_owned() }));
        assert_eq!(broken.len(), 1);
        assert!(!broken[0].passed && broken[0].message.contains("did not answer in time"));
    }

    #[test]
    fn results_are_read_from_the_list_the_harness_returns() {
        let reply = json!([
            { "name": "one", "passed": true, "message": "" },
            { "name": "two", "passed": false, "message": "not equal" },
        ]);
        let results = results_of(&reply).unwrap();
        assert!(results[0].passed);
        assert_eq!(
            results[1],
            TestResult { name: "two".to_owned(), passed: false, message: "not equal".to_owned() }
        );
    }

    #[test]
    fn an_answer_that_is_not_a_list_is_refused() {
        assert!(matches!(results_of(&json!({})), Err(BrowserError::Protocol(_))));
    }

    #[test]
    fn a_result_without_a_verdict_is_refused() {
        assert!(matches!(results_of(&json!([{ "name": "x" }])), Err(BrowserError::Protocol(_))));
    }
}
