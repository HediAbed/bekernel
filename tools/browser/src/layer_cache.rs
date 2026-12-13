use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use build_record::{LayerEntry, LayerManifest, MANIFEST_FILE};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::connection::{Event, locked};
use crate::error::{BrowserError, Outcome};
use crate::scratch;
use crate::screen::{POLL, desktop_is_shown, until};
use crate::server::serve_site;
use crate::tab::Tab;

const SET_PREFIX: &str = "bekernel-layer-cache-";
const LAYER_SUFFIX: &str = ".erofs";
const BOOT_DEADLINE: Duration = Duration::from_secs(240);
const BLANK_PAGE: &str = "about:blank";
const RENAMED_DIGEST: &str = "0123456789abcdef";
const RANGE_PREFIX: &str = "bytes=";
const RANGE_SEPARATOR: char = '-';
const RANGE_HEADER: &str = "range";
const MANIFEST_TEMPORARY_SUFFIX: &str = ".tmp";
const READY_PATH: &str = "/";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Range {
    start: u64,
    end: u64,
}

#[derive(Debug)]
struct Request {
    path: String,
    range: Option<Range>,
}

#[derive(Debug, Default)]
struct Ledger {
    fetched: HashMap<String, Vec<Range>>,
}

#[derive(Debug, Default)]
struct Counters {
    network: u64,
    cache: u64,
    network_bytes: f64,
    fetched: Vec<String>,
    refetched: Vec<String>,
    pending: HashMap<String, Request>,
    this_load: Vec<Request>,
    earlier: Ledger,
}

#[derive(Debug, Clone)]
pub struct LoadCount {
    pub network: u64,
    pub cache: u64,
    pub network_bytes: f64,
    pub fetched: Vec<String>,
    pub refetched: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct LayerCache {
    pub cold: LoadCount,
    pub reloaded: LoadCount,
    pub changed: LoadCount,
    pub replacement: String,
}

fn range_of(headers: &Value) -> Option<Range> {
    let (_, value) = headers.as_object()?.iter().find(|(name, _)| name.eq_ignore_ascii_case(RANGE_HEADER))?;
    let (start, end) = value.as_str()?.strip_prefix(RANGE_PREFIX)?.split_once(RANGE_SEPARATOR)?;
    Some(Range { start: start.parse().ok()?, end: end.parse().ok()? })
}

fn covered(ranges: &[Range], range: Range) -> bool {
    let mut from = range.start;
    let mut ordered = ranges.to_vec();
    ordered.sort_by_key(|known| known.start);
    for known in ordered {
        if known.start <= from && known.end >= from {
            from = known.end + 1;
        }
    }
    from > range.end
}

impl Ledger {
    fn refetches(&self, path: &str, range: Option<Range>) -> bool {
        let known = self.fetched.get(path).map_or(&[][..], Vec::as_slice);
        range.is_some_and(|range| covered(known, range))
    }

    fn record(&mut self, path: &str, range: Option<Range>) {
        let known = self.fetched.entry(path.to_owned()).or_default();
        known.extend(range);
    }
}

impl Counters {
    fn start_load(&mut self) {
        self.network = 0;
        self.cache = 0;
        self.network_bytes = 0.0;
        self.fetched.clear();
        self.refetched.clear();
        self.pending.clear();
        self.this_load.clear();
    }

    fn end_load(&mut self) -> LoadCount {
        for request in std::mem::take(&mut self.this_load) {
            self.earlier.record(&request.path, request.range);
        }
        LoadCount {
            network: self.network,
            cache: self.cache,
            network_bytes: self.network_bytes,
            fetched: self.fetched.clone(),
            refetched: self.refetched.clone(),
        }
    }

    fn answered(&mut self, request_id: &str, from_cache: bool) {
        let Some(Request { path, range }) = self
            .pending
            .get(request_id)
            .map(|request| Request { path: request.path.clone(), range: request.range })
        else {
            return;
        };
        if from_cache {
            self.cache += 1;
            return;
        }
        self.network += 1;
        if !self.fetched.contains(&path) {
            self.fetched.push(path.clone());
        }
        if self.earlier.refetches(&path, range)
            && let Some(range) = range
        {
            self.refetched.push(format!("{path} {}-{}", range.start, range.end));
        }
        self.this_load.push(Request { path, range });
    }

    fn observe(&mut self, event: &Event) {
        let request_id = event.params.get("requestId").and_then(Value::as_str).unwrap_or_default();
        match event.method.as_str() {
            "Network.requestWillBeSent" => self.requested(&event.params, request_id),
            "Network.responseReceived" => {
                let from_cache = event.params.pointer("/response/fromDiskCache").and_then(Value::as_bool);
                self.answered(request_id, from_cache.unwrap_or(false));
            }
            "Network.loadingFinished" if self.pending.contains_key(request_id) => {
                self.network_bytes +=
                    event.params.get("encodedDataLength").and_then(Value::as_f64).unwrap_or(0.0);
            }
            _ => {}
        }
    }

    fn requested(&mut self, params: &Value, request_id: &str) {
        let Some(url) = params.pointer("/request/url").and_then(Value::as_str) else { return };
        if !url.ends_with(LAYER_SUFFIX) {
            return;
        }
        let path = url_path(url);
        let range = params.pointer("/request/headers").and_then(range_of);
        self.pending.insert(request_id.to_owned(), Request { path, range });
    }
}

fn url_path(url: &str) -> String {
    let after_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    let path = after_scheme.find('/').map_or("/", |at| &after_scheme[at..]);
    path.split(['?', '#']).next().unwrap_or(path).to_owned()
}

fn watcher(counters: &Arc<Mutex<Counters>>) -> Arc<dyn Fn(&Event) + Send + Sync> {
    let counters = Arc::clone(counters);
    Arc::new(move |event: &Event| locked(&counters).observe(event))
}

struct LinkedSet {
    directory: TempDir,
    layers: Vec<LayerEntry>,
}

fn write_manifest(directory: &Path, layers: Vec<LayerEntry>) -> Outcome<()> {
    let text = LayerManifest { layers }
        .to_text()
        .map_err(|source| BrowserError::LayerManifest { path: directory.join(MANIFEST_FILE), source })?;
    let target = directory.join(MANIFEST_FILE);
    let temporary = directory.join(format!("{MANIFEST_FILE}{MANIFEST_TEMPORARY_SUFFIX}"));
    fs::write(&temporary, text).map_err(BrowserError::io(&temporary))?;
    fs::rename(&temporary, &target).map_err(BrowserError::io(&target))
}

fn read_manifest(layers_directory: &Path) -> Outcome<LayerManifest> {
    let path = layers_directory.join(MANIFEST_FILE);
    let text = fs::read_to_string(&path).map_err(BrowserError::io(&path))?;
    serde_json::from_str(&text).map_err(|source| BrowserError::LayerManifest { path, source })
}

fn link(original: &Path, link: &Path) -> Outcome<()> {
    symlink(original, link).map_err(BrowserError::io(link))
}

fn linked_set(layers_directory: &Path) -> Outcome<LinkedSet> {
    scratch::remove_stale(SET_PREFIX);
    let directory = scratch::create(SET_PREFIX)?;
    let layers = read_manifest(layers_directory)?.layers;
    for layer in &layers {
        link(&layers_directory.join(&layer.file), &directory.path().join(&layer.file))?;
    }
    write_manifest(directory.path(), layers.clone())?;
    Ok(LinkedSet { directory, layers })
}

fn load(tab: &Tab, url: &str, counters: &Mutex<Counters>) -> Outcome<LoadCount> {
    locked(counters).start_load();
    tab.send("Page.navigate", json!({ "url": BLANK_PAGE }))?;
    tab.send("Page.navigate", json!({ "url": url }))?;
    until(
        || desktop_is_shown(tab),
        BOOT_DEADLINE,
        POLL,
        "the desktop never showed while the layers were counted",
    )?;
    Ok(locked(counters).end_load())
}

fn rename_top_layer(set: &LinkedSet, layers_directory: &Path) -> Outcome<LayerEntry> {
    let top = set
        .layers
        .last()
        .ok_or_else(|| BrowserError::scenario("the layer manifest does not contain any layers"))?;
    let renamed = format!("{}-{RENAMED_DIGEST}", top.name);
    let replacement =
        LayerEntry { id: renamed.clone(), file: format!("{renamed}{LAYER_SUFFIX}"), ..top.clone() };
    let directory = set.directory.path();
    link(&layers_directory.join(&top.file), &directory.join(&replacement.file))?;
    let old = directory.join(&top.file);
    fs::remove_file(&old).map_err(BrowserError::io(&old))?;
    let mut layers = set.layers.clone();
    layers.pop();
    layers.push(replacement.clone());
    write_manifest(directory, layers)?;
    Ok(replacement)
}

pub fn measure_layer_cache(
    tab: &Tab,
    server: &Path,
    site: &Path,
    layers_directory: &Path,
) -> Outcome<LayerCache> {
    let layers_directory: PathBuf =
        std::path::absolute(layers_directory).map_err(BrowserError::io(layers_directory))?;
    let set = linked_set(&layers_directory)?;
    let hosted = serve_site(server, site, set.directory.path(), READY_PATH)?;
    let counters = Arc::new(Mutex::new(Counters::default()));
    tab.watch_workers(watcher(&counters))?;
    let cold = load(tab, &hosted.url, &counters)?;
    let reloaded = load(tab, &hosted.url, &counters)?;
    let replacement = rename_top_layer(&set, &layers_directory)?;
    let changed = load(tab, &hosted.url, &counters)?;
    Ok(LayerCache { cold, reloaded, changed, replacement: format!("/image/{}", replacement.file) })
}

pub fn layer_cache_problems(measured: &LayerCache) -> Vec<String> {
    let mut problems = Vec::new();
    if measured.cold.network == 0 {
        problems.push("the first load fetched no layer from the network".to_owned());
    }
    if measured.reloaded.cache == 0 {
        problems.push("a reload answered no layer request from the browser cache".to_owned());
    }
    for (what, count) in
        [("a reload", &measured.reloaded), ("a reload after the top layer changed", &measured.changed)]
    {
        if !count.refetched.is_empty() {
            problems.push(format!(
                "{what} fetched layer bytes it already had again: {}",
                count.refetched.join(", ")
            ));
        }
    }
    if !measured.changed.fetched.contains(&measured.replacement) {
        problems.push("the changed top layer was not fetched".to_owned());
    }
    problems
}

pub fn layer_cache_lines(measured: &LayerCache) -> Vec<String> {
    let line = |what: &str, count: &LoadCount| {
        format!(
            "{what}: {} layer requests from the network ({} bytes, {} for bytes fetched before), {} from the cache",
            count.network,
            count.network_bytes,
            count.refetched.len(),
            count.cache
        )
    };
    vec![
        line("first load", &measured.cold),
        line("reload", &measured.reloaded),
        line("reload after changing only the top layer", &measured.changed),
        format!("layers fetched after changing only the top layer: {}", measured.changed.fetched.join(", ")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(method: &str, params: Value) -> Event {
        Event { method: method.to_owned(), params }
    }

    fn requested(counters: &mut Counters, id: &str, url: &str, range: Option<&str>) {
        let headers = range.map_or(json!({}), |value| json!({ "Range": value }));
        let params = json!({ "requestId": id, "request": { "url": url, "headers": headers } });
        counters.observe(&event("Network.requestWillBeSent", params));
    }

    fn answered(counters: &mut Counters, id: &str, from_cache: bool) {
        let params = json!({ "requestId": id, "response": { "fromDiskCache": from_cache } });
        counters.observe(&event("Network.responseReceived", params));
        let finished = json!({ "requestId": id, "encodedDataLength": 100 });
        counters.observe(&event("Network.loadingFinished", finished));
    }

    #[test]
    fn a_range_header_is_read_whatever_the_case_of_its_name() {
        let range = range_of(&json!({ "range": "bytes=10-19" }));
        assert_eq!(range, Some(Range { start: 10, end: 19 }));
        assert_eq!(range_of(&json!({ "Range": "bytes=0-1" })), Some(Range { start: 0, end: 1 }));
        assert_eq!(range_of(&json!({ "Accept": "*/*" })), None);
        assert_eq!(range_of(&json!({ "Range": "bytes=5-" })), None);
    }

    #[test]
    fn a_range_is_covered_when_earlier_ranges_leave_no_gap_in_it() {
        let known = [Range { start: 10, end: 19 }, Range { start: 0, end: 9 }];
        assert!(covered(&known, Range { start: 5, end: 15 }));
        assert!(!covered(&known, Range { start: 5, end: 25 }));
        assert!(!covered(&[], Range { start: 0, end: 0 }));
    }

    #[test]
    fn a_layer_url_is_reduced_to_its_path() {
        assert_eq!(url_path("http://127.0.0.1:7317/image/a.erofs?x=1"), "/image/a.erofs");
    }

    #[test]
    fn a_range_fetched_twice_in_two_loads_is_counted_as_fetched_again() {
        let mut counters = Counters::default();
        counters.start_load();
        requested(&mut counters, "1", "http://h/image/a.erofs", Some("bytes=0-9"));
        answered(&mut counters, "1", false);
        let first = counters.end_load();
        assert_eq!((first.network, first.cache, first.network_bytes), (1, 0, 100.0));
        assert_eq!(first.refetched, Vec::<String>::new());
        counters.start_load();
        requested(&mut counters, "2", "http://h/image/a.erofs", Some("bytes=0-9"));
        answered(&mut counters, "2", false);
        assert_eq!(counters.end_load().refetched, vec!["/image/a.erofs 0-9"]);
    }

    #[test]
    fn a_range_answered_from_the_cache_is_not_a_network_fetch() {
        let mut counters = Counters::default();
        counters.start_load();
        requested(&mut counters, "1", "http://h/image/a.erofs", Some("bytes=0-9"));
        answered(&mut counters, "1", true);
        let load = counters.end_load();
        assert_eq!((load.network, load.cache), (0, 1));
        assert_eq!(load.fetched, Vec::<String>::new());
    }

    #[test]
    fn requests_that_are_not_layers_are_ignored() {
        let mut counters = Counters::default();
        counters.start_load();
        requested(&mut counters, "1", "http://h/host/main.js", None);
        answered(&mut counters, "1", false);
        assert_eq!(counters.end_load().network, 0);
    }

    fn count(network: u64, cache: u64) -> LoadCount {
        LoadCount { network, cache, network_bytes: 0.0, fetched: Vec::new(), refetched: Vec::new() }
    }

    fn measured() -> LayerCache {
        LayerCache {
            cold: count(3, 0),
            reloaded: count(0, 3),
            changed: LoadCount { fetched: vec!["/image/new.erofs".to_owned()], ..count(1, 2) },
            replacement: "/image/new.erofs".to_owned(),
        }
    }

    #[test]
    fn a_cache_that_serves_every_reload_and_fetches_only_the_changed_layer_has_no_problem() {
        assert_eq!(layer_cache_problems(&measured()), Vec::<String>::new());
    }

    #[test]
    fn each_broken_cache_expectation_is_its_own_problem() {
        let mut broken = measured();
        broken.cold.network = 0;
        broken.reloaded.cache = 0;
        broken.reloaded.refetched = vec!["/image/a.erofs 0-9".to_owned()];
        broken.changed.fetched.clear();
        assert_eq!(layer_cache_problems(&broken).len(), 4);
    }
}
