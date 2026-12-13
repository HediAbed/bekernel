use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use crate::chrome::{Chrome, View};
use crate::desktop::{TerminalTimes, measure_desktop, measure_desktop_without_audio_api, measure_terminal};
use crate::error::{BrowserError, Outcome};
use crate::layer_cache::measure_layer_cache;
use crate::report::{Report, describe, problems_of};
use crate::server::serve_site;
use crate::tab::Tab;
use crate::targets::Targets;

const VIEW: View = View { width: 1365, height: 768 };
const PICTURE_FORMAT: &str = "png";
const PICTURE_PREFIX: &str = "bekernel-browser-failure-";
const NO_PICTURE: &str = "none could be taken";
const READY_PATH: &str = "/";

fn picture_of(tab: &Tab, site: &Path) -> Outcome<PathBuf> {
    let reply = tab.send("Page.captureScreenshot", json!({ "format": PICTURE_FORMAT }))?;
    let data = reply
        .get("data")
        .and_then(Value::as_str)
        .ok_or_else(|| BrowserError::Protocol("the screenshot has no data".to_owned()))?;
    let bytes = STANDARD.decode(data).map_err(|error| BrowserError::Protocol(error.to_string()))?;
    let directory = tempfile::Builder::new()
        .prefix(PICTURE_PREFIX)
        .tempdir()
        .map_err(BrowserError::io(std::env::temp_dir()))?
        .keep();
    let name = site.parent().and_then(Path::file_name).map_or_else(
        || PICTURE_FORMAT.to_owned(),
        |name| format!("{}.{PICTURE_FORMAT}", name.to_string_lossy()),
    );
    let file = directory.join(name);
    fs::write(&file, bytes).map_err(BrowserError::io(&file))?;
    Ok(file)
}

fn explained(error: &BrowserError, tab: &Tab, site: &Path) -> BrowserError {
    let picture =
        picture_of(tab, site).map_or_else(|_| NO_PICTURE.to_owned(), |file| file.display().to_string());
    BrowserError::scenario(format!("{error} ({}; the screen at that moment: {picture})", site.display()))
}

fn measure<T>(
    chrome: &Chrome,
    run: &Targets,
    scenario: impl FnOnce(&Chrome, &Tab, &str) -> Outcome<T>,
) -> Outcome<T> {
    let served = serve_site(&run.server, &run.site, &run.layers, READY_PATH)?;
    let tab = chrome.open()?;
    let outcome = scenario(chrome, &tab, &served.url).map_err(|error| explained(&error, &tab, &run.site));
    let _ = tab.close();
    outcome
}

fn measure_layers(chrome: &Chrome, run: &Targets) -> Outcome<crate::layer_cache::LayerCache> {
    let tab = chrome.open()?;
    let outcome = measure_layer_cache(&tab, &run.server, &run.site, &run.layers)
        .map_err(|error| explained(&error, &tab, &run.site));
    let _ = tab.close();
    outcome
}

pub fn run_desktop(run: &Targets) -> Outcome<Report> {
    let chrome = Chrome::launch(&run.browser, VIEW)?;
    let measured = measure(&chrome, run, measure_desktop);
    let outcome = measured.and_then(|measured| {
        let without_audio = measure(&chrome, run, measure_desktop_without_audio_api)?;
        let cache = measure_layers(&chrome, run)?;
        Ok(Report {
            problems: problems_of(&measured, &without_audio, &cache),
            summary: describe(&measured, &without_audio, &cache),
        })
    });
    chrome.close();
    outcome
}

fn terminal_line(index: u32, outcome: &Outcome<TerminalTimes>) -> String {
    match outcome {
        Ok(times) => format!(
            "run {index}: passed, settled in {} ms, terminal drawn in {} ms, key on screen in {} ms",
            times.ready, times.terminal, times.key
        ),
        Err(error) => format!("run {index}: failed, {error}"),
    }
}

pub fn run_terminal(run: &Targets, repeat: u32) -> Outcome<Report> {
    let chrome = Chrome::launch(&run.browser, VIEW)?;
    let outcomes: Vec<Outcome<TerminalTimes>> =
        (0..repeat).map(|_| measure(&chrome, run, measure_terminal)).collect();
    chrome.close();
    let mut lines: Vec<String> =
        (1..).zip(&outcomes).map(|(index, outcome)| terminal_line(index, outcome)).collect();
    let failed: Vec<String> = lines.iter().filter(|line| line.contains(": failed, ")).cloned().collect();
    lines.push(format!("{} of {repeat} runs passed", outcomes.len() - failed.len()));
    Ok(Report { problems: failed, summary: lines.join("\n") })
}
