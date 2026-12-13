use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::connection::{Connection, locked};
use crate::error::{BrowserError, Outcome};
use crate::scratch;
use crate::tab::Tab;

const PROFILE_PREFIX: &str = "bekernel-browser-";
const ENDPOINT_MARKER: &str = "DevTools listening on ";
const START_DEADLINE: Duration = Duration::from_secs(30);
const BLANK_PAGE: &str = "about:blank";
const DEVICE_SCALE: u32 = 1;
const REMOVAL_RETRIES: u32 = 10;
const REMOVAL_RETRY: Duration = Duration::from_millis(200);
const EXIT_DEADLINE: Duration = Duration::from_secs(10);
const EXIT_POLL: Duration = Duration::from_millis(20);
const CLIPBOARD_PERMISSIONS: [&str; 2] = ["clipboardReadWrite", "clipboardSanitizedWrite"];
const PROCESS_INFO_METHOD: &str = "SystemInfo.getProcessInfo";
const RENDERER_PROCESS: &str = "renderer";
const MUTE_FLAG: &str = "--mute-audio";
const ORIGIN_END: &str = "/";
const ORIGIN_SCHEME_END: &str = "://";

#[derive(Debug, Clone, Copy)]
pub struct View {
    pub width: u32,
    pub height: u32,
}

pub fn launch_arguments(profile: &Path, view: View) -> Vec<String> {
    vec![
        "--headless=new".to_owned(),
        "--remote-debugging-port=0".to_owned(),
        format!("--user-data-dir={}", profile.display()),
        format!("--window-size={},{}", view.width, view.height),
        MUTE_FLAG.to_owned(),
        "--no-first-run".to_owned(),
        "--no-default-browser-check".to_owned(),
        BLANK_PAGE.to_owned(),
    ]
}

fn endpoint_in(output: &str) -> Option<String> {
    let start = output.find(ENDPOINT_MARKER)? + ENDPOINT_MARKER.len();
    output[start..].split_whitespace().next().map(str::to_owned)
}

fn origin_of(url: &str) -> &str {
    let after_scheme = url.find(ORIGIN_SCHEME_END).map_or(0, |at| at + ORIGIN_SCHEME_END.len());
    let end = url[after_scheme..].find(ORIGIN_END).map_or(url.len(), |at| after_scheme + at);
    &url[..end]
}

fn remove_profile(profile: &Path) {
    for _ in 0..REMOVAL_RETRIES {
        if fs::remove_dir_all(profile).is_ok() || !profile.exists() {
            return;
        }
        thread::sleep(REMOVAL_RETRY);
    }
}

fn listen_to_stderr(child: &mut Child, seen: Arc<Mutex<String>>) -> mpsc::Receiver<String> {
    let (found, endpoint) = mpsc::channel();
    let Some(stderr) = child.stderr.take() else { return endpoint };
    thread::spawn(move || {
        let mut announced = false;
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            let mut text = locked(&seen);
            text.push_str(&line);
            text.push('\n');
            if !announced && let Some(address) = endpoint_in(&text) {
                announced = true;
                let _ = found.send(address);
            }
        }
    });
    endpoint
}

fn await_endpoint(endpoint: &mpsc::Receiver<String>, seen: &Mutex<String>) -> Outcome<String> {
    match endpoint.recv_timeout(START_DEADLINE) {
        Ok(address) => Ok(address),
        Err(RecvTimeoutError::Timeout) => Err(BrowserError::StartTimedOut { output: locked(seen).clone() }),
        Err(RecvTimeoutError::Disconnected) => {
            Err(BrowserError::ExitedEarly { output: locked(seen).clone() })
        }
    }
}

#[derive(Debug)]
pub struct Chrome {
    child: Child,
    profile: PathBuf,
    connection: Arc<Connection>,
    view: View,
}

impl Chrome {
    pub fn launch(executable: &Path, view: View) -> Outcome<Self> {
        scratch::remove_stale(PROFILE_PREFIX);
        let profile = scratch::create(PROFILE_PREFIX)?.keep();
        let mut child = Command::new(executable)
            .args(launch_arguments(&profile, view))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|source| BrowserError::Launch { program: executable.display().to_string(), source })?;
        let seen = Arc::new(Mutex::new(String::new()));
        let endpoint = listen_to_stderr(&mut child, Arc::clone(&seen));
        let connected = await_endpoint(&endpoint, &seen).and_then(|address| Connection::connect(&address));
        match connected {
            Ok(connection) => Ok(Self { child, profile, connection, view }),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                remove_profile(&profile);
                Err(error)
            }
        }
    }

    pub fn open(&self) -> Outcome<Tab> {
        let target = self.connection.send("Target.createTarget", json!({ "url": BLANK_PAGE }), None)?;
        let target_id = text_of(&target, "targetId")?;
        let attached = self.connection.send(
            "Target.attachToTarget",
            json!({ "targetId": target_id, "flatten": true }),
            None,
        )?;
        let tab = Tab::new(Arc::clone(&self.connection), target_id, text_of(&attached, "sessionId")?);
        tab.send("Runtime.enable", json!({}))?;
        tab.send("Page.enable", json!({}))?;
        tab.send("Emulation.setFocusEmulationEnabled", json!({ "enabled": true }))?;
        tab.send(
            "Emulation.setDeviceMetricsOverride",
            json!({
                "width": self.view.width,
                "height": self.view.height,
                "deviceScaleFactor": DEVICE_SCALE,
                "mobile": false,
            }),
        )?;
        Ok(tab)
    }

    pub fn grant_clipboard(&self, url: &str) -> Outcome<()> {
        let params = json!({ "origin": origin_of(url), "permissions": CLIPBOARD_PERMISSIONS });
        self.connection.send("Browser.grantPermissions", params, None).map(drop)
    }

    pub fn renderer_cpu_seconds(&self) -> Outcome<f64> {
        let reply = self.connection.send(PROCESS_INFO_METHOD, json!({}), None)?;
        let processes = reply.get("processInfo").and_then(Value::as_array).cloned().unwrap_or_default();
        Ok(processes
            .iter()
            .filter(|entry| entry.get("type").and_then(Value::as_str) == Some(RENDERER_PROCESS))
            .filter_map(|entry| entry.get("cpuTime").and_then(Value::as_f64))
            .sum())
    }

    fn wait_for_exit(&mut self) {
        let end = Instant::now() + EXIT_DEADLINE;
        while Instant::now() < end {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            thread::sleep(EXIT_POLL);
        }
    }

    pub fn close(mut self) {
        self.connection.close();
        let _ = self.child.kill();
        self.wait_for_exit();
        remove_profile(&self.profile);
    }
}

impl Drop for Chrome {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        remove_profile(&self.profile);
    }
}

fn text_of(reply: &Value, field: &str) -> Outcome<String> {
    reply
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| BrowserError::Protocol(format!("the reply has no {field}: {reply}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: View = View { width: 1280, height: 720 };

    #[test]
    fn the_test_browser_is_started_with_its_audio_output_muted() {
        let arguments = launch_arguments(Path::new("/tmp/bekernel-browser-profile"), VIEW);
        assert!(arguments.iter().any(|argument| argument == MUTE_FLAG));
    }

    #[test]
    fn the_window_and_the_profile_come_from_the_arguments() {
        let arguments = launch_arguments(Path::new("/tmp/profile"), VIEW);
        assert!(arguments.contains(&"--window-size=1280,720".to_owned()));
        assert!(arguments.contains(&"--user-data-dir=/tmp/profile".to_owned()));
        assert!(arguments.contains(&"--headless=new".to_owned()));
    }

    #[test]
    fn the_endpoint_is_the_address_the_browser_announces() {
        let output = "noise\nDevTools listening on ws://127.0.0.1:41234/devtools/browser/abc\nmore\n";
        assert_eq!(endpoint_in(output).as_deref(), Some("ws://127.0.0.1:41234/devtools/browser/abc"));
        assert_eq!(endpoint_in("noise only\n"), None);
    }

    #[test]
    fn an_origin_is_the_scheme_and_the_authority() {
        assert_eq!(origin_of("http://127.0.0.1:7317/"), "http://127.0.0.1:7317");
        assert_eq!(origin_of("http://127.0.0.1:7317"), "http://127.0.0.1:7317");
        assert_eq!(origin_of("http://localhost:80/a/b?c"), "http://localhost:80");
    }
}
