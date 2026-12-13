use std::{fmt::Write as _, fs, net::SocketAddr, time::Duration};

use bekernel_server::{Policy, ServeOptions, ServerConfig, router, wisp::limits::Limits};
use tempfile::TempDir;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
    time::timeout,
};

pub type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub const TIMEOUT: Duration = Duration::from_secs(10);
pub const LOOPBACK: &str = "127.0.0.1";
pub const IMAGE_NAME: &str = "desktop-0123456789abcdef.erofs";
pub const MANIFEST_NAME: &str = "layers.json";
pub const MANIFEST_BODY: &str = "{\"layers\":[]}";
pub const IMAGE_LEN: usize = 300_000;
pub const PAGE_HTML: &str = "<!doctype html><title>desktop</title>";
pub const SECRET_FILE_CONTENT: &str = "do not serve";
pub const WASM_MAGIC: [u8; 8] = [0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00];

const IMAGE_PATTERN_MODULUS: usize = 251;
const HEADER_END: &[u8] = b"\r\n\r\n";

pub fn image_bytes() -> Vec<u8> {
    (0..IMAGE_LEN).map(|index| u8::try_from(index % IMAGE_PATTERN_MODULUS).unwrap_or_default()).collect()
}

#[derive(Debug)]
pub struct TestServer {
    pub address: SocketAddr,
    task: JoinHandle<()>,
    _files: TempDir,
}

impl TestServer {
    pub async fn start(policy: Policy) -> TestResult<Self> {
        Self::configured(policy, Limits::DEFAULT, ServeOptions::DEFAULT).await
    }

    pub async fn with_limits(policy: Policy, limits: Limits) -> TestResult<Self> {
        Self::configured(policy, limits, ServeOptions::DEFAULT).await
    }

    pub async fn configured(policy: Policy, limits: Limits, options: ServeOptions) -> TestResult<Self> {
        let files = TempDir::new()?;
        let site_dir = files.path().join("site");
        fs::create_dir_all(site_dir.join("sub"))?;
        fs::write(site_dir.join("index.html"), PAGE_HTML)?;
        fs::write(site_dir.join("app.js"), "export {};")?;
        fs::write(site_dir.join("app.mjs"), "export {};")?;
        fs::write(site_dir.join("style.css"), "body{}")?;
        fs::write(site_dir.join("logo.svg"), "<svg xmlns=\"http://www.w3.org/2000/svg\"/>")?;
        fs::write(site_dir.join("kernel.wasm"), WASM_MAGIC)?;
        fs::write(site_dir.join("data.json"), "{}")?;
        fs::write(site_dir.join("sub").join("index.html"), "sub page")?;
        fs::write(site_dir.join(".secret"), SECRET_FILE_CONTENT)?;
        fs::write(site_dir.join("sub").join(".hidden"), SECRET_FILE_CONTENT)?;
        fs::write(files.path().join("outside.txt"), SECRET_FILE_CONTENT)?;
        let layers_dir = files.path().join("layers");
        fs::create_dir_all(&layers_dir)?;
        fs::write(layers_dir.join(IMAGE_NAME), image_bytes())?;
        fs::write(layers_dir.join(MANIFEST_NAME), MANIFEST_BODY)?;
        fs::write(layers_dir.join(".secret"), SECRET_FILE_CONTENT)?;

        let listener = TcpListener::bind((LOOPBACK, 0)).await?;
        let address = listener.local_addr()?;
        let app = router(ServerConfig { site_dir, layers_dir, policy, limits })?;
        let task = tokio::spawn(async move {
            bekernel_server::serve(listener, app, std::future::pending(), options).await;
        });
        Ok(Self { address, task, _files: files })
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Debug)]
pub struct HttpResponse {
    pub status: u16,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

pub async fn http(
    address: SocketAddr,
    method: &str,
    path: &str,
    extra_headers: &[(&str, &str)],
) -> TestResult<HttpResponse> {
    let mut request = format!("{method} {path} HTTP/1.1\r\n");
    if !extra_headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("host")) {
        write!(request, "Host: {address}\r\n")?;
    }
    for (name, value) in extra_headers {
        write!(request, "{name}: {value}\r\n")?;
    }
    request.push_str("Connection: close\r\n\r\n");
    let mut stream = TcpStream::connect(address).await?;
    stream.write_all(request.as_bytes()).await?;
    let mut raw = Vec::new();
    timeout(TIMEOUT, stream.read_to_end(&mut raw)).await??;
    parse_response(&raw)
}

pub async fn get(address: SocketAddr, path: &str) -> TestResult<HttpResponse> {
    http(address, "GET", path, &[]).await
}

fn parse_response(raw: &[u8]) -> TestResult<HttpResponse> {
    let split = raw
        .windows(HEADER_END.len())
        .position(|window| window == HEADER_END)
        .ok_or("response has no header terminator")?;
    let head = std::str::from_utf8(&raw[..split])?;
    let body = raw[split + HEADER_END.len()..].to_vec();
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .ok_or("response has no status line")?
        .parse()?;
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
        .collect();
    Ok(HttpResponse { status, headers, body })
}
