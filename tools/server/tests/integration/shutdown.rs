use std::time::{Duration, Instant};

use bekernel_server::{Policy, ServeOptions, ServerConfig, router, wisp::limits::Limits};
use tempfile::TempDir;
use tokio::{
    io::AsyncWriteExt,
    net::{TcpListener, TcpStream},
    sync::oneshot,
    time::{sleep, timeout},
};
use tokio_tungstenite::{connect_async, tungstenite::client::IntoClientRequest};

use crate::support::{IMAGE_NAME, LOOPBACK, TIMEOUT, TestResult, get};

const SHORT_GRACE: Duration = Duration::from_millis(300);
const STALL_SETTLE: Duration = Duration::from_millis(200);
const SMALL_IMAGE_BYTES: u64 = 5;
const STALLED_IMAGE_BYTES: u64 = 256 * 1024 * 1024;

struct RunningServer {
    address: std::net::SocketAddr,
    stop: oneshot::Sender<()>,
    task: tokio::task::JoinHandle<()>,
    _files: TempDir,
}

async fn start(image_len: u64) -> TestResult<RunningServer> {
    let files = TempDir::new()?;
    let site_dir = files.path().join("site");
    std::fs::create_dir_all(&site_dir)?;
    std::fs::write(site_dir.join("index.html"), "ok")?;
    let layers_dir = files.path().join("layers");
    std::fs::create_dir_all(&layers_dir)?;
    std::fs::File::create(layers_dir.join(IMAGE_NAME))?.set_len(image_len)?;
    let listener = TcpListener::bind((LOOPBACK, 0)).await?;
    let address = listener.local_addr()?;
    let app =
        router(ServerConfig { site_dir, layers_dir, policy: Policy::strict(), limits: Limits::DEFAULT })?;
    let (stop, stopped) = oneshot::channel::<()>();
    let task = tokio::spawn(bekernel_server::serve(
        listener,
        app,
        async move {
            stopped.await.ok();
        },
        ServeOptions { grace: SHORT_GRACE, header_read_timeout: bekernel_server::HEADER_READ_TIMEOUT },
    ));
    Ok(RunningServer { address, stop, task, _files: files })
}

#[tokio::test]
async fn idle_server_stops_promptly_when_signalled() -> TestResult {
    let running = start(SMALL_IMAGE_BYTES).await?;
    assert_eq!(get(running.address, "/").await?.status, 200);
    let began = Instant::now();
    running.stop.send(()).map_err(|()| "server already stopped")?;
    timeout(TIMEOUT, running.task).await??;
    assert!(began.elapsed() < TIMEOUT);
    Ok(())
}

#[tokio::test]
async fn open_wisp_connection_does_not_block_shutdown_beyond_the_grace_period() -> TestResult {
    let running = start(SMALL_IMAGE_BYTES).await?;
    let origin = format!("http://{}", running.address);
    let mut request = format!("ws://{}/wisp/", running.address).into_client_request()?;
    request.headers_mut().insert("Origin", origin.parse()?);
    let (_socket, _) = connect_async(request).await?;
    let began = Instant::now();
    running.stop.send(()).map_err(|()| "server already stopped")?;
    timeout(TIMEOUT, running.task).await??;
    assert!(began.elapsed() < SHORT_GRACE + TIMEOUT);
    Ok(())
}

#[tokio::test]
async fn stalled_download_is_cut_off_when_the_grace_period_expires() -> TestResult {
    let running = start(STALLED_IMAGE_BYTES).await?;
    let mut download = TcpStream::connect(running.address).await?;
    let request = format!("GET /image/{IMAGE_NAME} HTTP/1.1\r\nHost: {}\r\n\r\n", running.address);
    download.write_all(request.as_bytes()).await?;
    sleep(STALL_SETTLE).await;
    let began = Instant::now();
    running.stop.send(()).map_err(|()| "server already stopped")?;
    timeout(TIMEOUT, running.task).await??;
    assert!(began.elapsed() >= SHORT_GRACE, "shutdown did not wait for the in-flight download");
    Ok(())
}
