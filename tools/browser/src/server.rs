use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use crate::connection::locked;
use crate::error::{BrowserError, Outcome};

const SITE_FLAG: &str = "--site";
const LAYERS_FLAG: &str = "--layers";
const PORT_FLAG: &str = "--port";
const PICK_A_PORT: &str = "0";
const ANNOUNCE_PREFIX: &str = "bekernel: http://";
const ANNOUNCE_SUFFIX: char = '/';
const READY_DEADLINE: Duration = Duration::from_secs(30);
const READY_POLL: Duration = Duration::from_millis(100);
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const SERVER_LOG_TAIL: usize = 2000;
const SUCCESS_STATUS_PREFIX: &str = "HTTP/1.1 2";

#[derive(Debug)]
pub struct ServedSite {
    pub url: String,
    child: Child,
}

impl Drop for ServedSite {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn answers(address: SocketAddr, path: &str) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(&address, PROBE_TIMEOUT) else { return false };
    let request = format!("GET {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
    if stream.set_read_timeout(Some(PROBE_TIMEOUT)).is_err() || stream.write_all(request.as_bytes()).is_err()
    {
        return false;
    }
    let mut status = String::new();
    BufReader::new(stream).read_line(&mut status).is_ok() && status.starts_with(SUCCESS_STATUS_PREFIX)
}

fn keep_tail(text: &mut String, limit: usize) {
    if let Some(excess) = text.len().checked_sub(limit) {
        let cut = (excess..=text.len()).find(|at| text.is_char_boundary(*at)).unwrap_or(text.len());
        text.drain(..cut);
    }
}

fn collect_log(child: &mut Child) -> Arc<Mutex<String>> {
    let said = Arc::new(Mutex::new(String::new()));
    if let Some(stderr) = child.stderr.take() {
        let said = Arc::clone(&said);
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let mut text = locked(&said);
                text.push_str(&line);
                text.push('\n');
                keep_tail(&mut text, SERVER_LOG_TAIL);
            }
        });
    }
    said
}

fn announced_address(line: &str) -> Option<SocketAddr> {
    line.trim().strip_prefix(ANNOUNCE_PREFIX)?.strip_suffix(ANNOUNCE_SUFFIX)?.parse().ok()
}

fn collect_announcement(child: &mut Child) -> mpsc::Receiver<String> {
    let (announced, line) = mpsc::channel();
    if let Some(stdout) = child.stdout.take() {
        thread::spawn(move || {
            let mut lines = BufReader::new(stdout).lines().map_while(Result::ok);
            if let Some(first) = lines.next() {
                let _ = announced.send(first);
            }
            lines.for_each(drop);
        });
    }
    line
}

fn await_address(
    child: &mut Child,
    line: &mpsc::Receiver<String>,
    said: &Mutex<String>,
) -> Outcome<SocketAddr> {
    match line.recv_timeout(READY_DEADLINE) {
        Ok(text) => announced_address(&text).ok_or(BrowserError::ServerAnnouncement(text)),
        Err(mpsc::RecvTimeoutError::Timeout) => Err(BrowserError::ServerUnannounced),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            let status = child.wait().map_err(BrowserError::ServerLaunch)?;
            Err(BrowserError::ServerExited { status: status.to_string(), output: locked(said).clone() })
        }
    }
}

fn until_ready(child: &mut Child, address: SocketAddr, path: &str, said: &Mutex<String>) -> Outcome<()> {
    let deadline = Instant::now() + READY_DEADLINE;
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait().map_err(BrowserError::ServerLaunch)? {
            return Err(BrowserError::ServerExited {
                status: status.to_string(),
                output: locked(said).clone(),
            });
        }
        if answers(address, path) {
            return Ok(());
        }
        thread::sleep(READY_POLL);
    }
    Err(BrowserError::ServerSilent { url: format!("http://{address}{path}") })
}

pub fn serve_site(executable: &Path, site: &Path, layers: &Path, ready_path: &str) -> Outcome<ServedSite> {
    let mut child = Command::new(executable)
        .args([SITE_FLAG])
        .arg(site)
        .arg(LAYERS_FLAG)
        .arg(layers)
        .args([PORT_FLAG, PICK_A_PORT])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(BrowserError::ServerLaunch)?;
    let said = collect_log(&mut child);
    let line = collect_announcement(&mut child);
    let mut served = ServedSite { url: String::new(), child };
    let address = await_address(&mut served.child, &line, &said)?;
    served.url = format!("http://{address}/");
    until_ready(&mut served.child, address, ready_path, &said)?;
    Ok(served)
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, TcpListener};

    use super::*;

    const LOOPBACK: Ipv4Addr = Ipv4Addr::LOCALHOST;

    #[test]
    fn keeps_only_the_end_of_a_long_log() {
        let mut text = "abcdef".to_owned();
        keep_tail(&mut text, 4);
        assert_eq!(text, "cdef");
    }

    #[test]
    fn cuts_a_log_on_a_character_boundary() {
        let mut text = "aé日b".to_owned();
        keep_tail(&mut text, 4);
        assert_eq!(text, "日b");
    }

    #[test]
    fn the_announced_address_is_read_from_the_line_the_server_prints() {
        assert_eq!(
            announced_address("bekernel: http://127.0.0.1:41234/\n"),
            Some(SocketAddr::from((LOOPBACK, 41234)))
        );
        assert_eq!(announced_address("bekernel: listening"), None);
        assert_eq!(announced_address("bekernel: http://localhost:80/"), None);
    }

    #[test]
    fn a_closed_port_does_not_answer() {
        let port = TcpListener::bind((LOOPBACK, 0)).unwrap().local_addr().unwrap().port();
        assert!(!answers(SocketAddr::from((LOOPBACK, port)), "/"));
    }

    #[test]
    fn a_listener_that_replies_with_a_success_status_answers() {
        let listener = TcpListener::bind((LOOPBACK, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let reply = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 64];
            let _ = std::io::Read::read(&mut stream, &mut request);
            stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
        });
        assert!(answers(address, "/"));
        reply.join().unwrap();
    }
}
