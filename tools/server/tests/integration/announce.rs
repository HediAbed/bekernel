use std::{
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
};

use tempfile::TempDir;

use crate::support::{LOOPBACK, TIMEOUT, TestResult, get};

const ANNOUNCE_PREFIX: &str = "bekernel: http://";

#[tokio::test]
async fn a_server_started_on_port_zero_announces_the_port_it_holds() -> TestResult {
    let files = TempDir::new()?;
    std::fs::write(files.path().join("index.html"), "ok")?;
    let mut child = Command::new(env!("CARGO_BIN_EXE_bekernel-server"))
        .args(["--port", "0", "--host", LOOPBACK, "--site"])
        .arg(files.path())
        .arg("--layers")
        .arg(files.path())
        .stdout(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().ok_or("the server has no stdout")?;
    let (announced, line) = mpsc::channel();
    thread::spawn(move || {
        let mut text = String::new();
        let read = BufReader::new(stdout).read_line(&mut text);
        announced.send(read.map(|_| text)).ok();
    });
    let outcome = async {
        let text = line.recv_timeout(TIMEOUT)??;
        let address = text
            .trim()
            .strip_prefix(ANNOUNCE_PREFIX)
            .and_then(|rest| rest.strip_suffix('/'))
            .ok_or("the announcement is not an address")?;
        assert_ne!(address.rsplit(':').next(), Some("0"), "{text}");
        assert_eq!(get(address.parse()?, "/").await?.status, 200);
        TestResult::Ok(())
    }
    .await;
    child.kill().ok();
    child.wait()?;
    outcome
}
