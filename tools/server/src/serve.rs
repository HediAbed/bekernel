use std::{future::Future, io, pin::pin, time::Duration};

use axum::Router;
use hyper::server::conn::http1;
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    service::TowerToHyperService,
};
use tokio::{net::TcpListener, net::TcpStream, sync::watch, task::JoinSet, time::sleep};

const SHUTDOWN_GRACE_SECONDS: u64 = 5;
const HEADER_READ_TIMEOUT_SECONDS: u64 = 10;
const ACCEPT_ERROR_BACKOFF: Duration = Duration::from_secs(1);

pub const SHUTDOWN_GRACE: Duration = Duration::from_secs(SHUTDOWN_GRACE_SECONDS);
pub const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(HEADER_READ_TIMEOUT_SECONDS);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServeOptions {
    pub grace: Duration,
    pub header_read_timeout: Duration,
}

impl ServeOptions {
    pub const DEFAULT: Self = Self { grace: SHUTDOWN_GRACE, header_read_timeout: HEADER_READ_TIMEOUT };
}

pub async fn serve<S>(listener: TcpListener, router: Router, shutdown: S, options: ServeOptions)
where
    S: Future<Output = ()> + Send + 'static,
{
    let (stop, stopped) = watch::channel(false);
    let mut connections = JoinSet::new();
    tokio::select! {
        () = accept_connections(&listener, &router, &mut connections, &stopped, options.header_read_timeout) => {},
        () = shutdown => {},
    }
    stop.send_replace(true);
    tokio::select! {
        () = drain(&mut connections) => {},
        () = sleep(options.grace) => {},
    }
}

async fn drain(connections: &mut JoinSet<()>) {
    while connections.join_next().await.is_some() {}
}

async fn accept_connections(
    listener: &TcpListener,
    router: &Router,
    connections: &mut JoinSet<()>,
    stopped: &watch::Receiver<bool>,
    header_read_timeout: Duration,
) {
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    connections.spawn(serve_connection(stream, router.clone(), stopped.clone(), header_read_timeout));
                }
                Err(error) if is_connection_error(&error) => {}
                Err(_) => sleep(ACCEPT_ERROR_BACKOFF).await,
            },
            Some(_) = connections.join_next() => {},
        }
    }
}

fn is_connection_error(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::ConnectionRefused | io::ErrorKind::ConnectionAborted | io::ErrorKind::ConnectionReset
    )
}

async fn serve_connection(
    stream: TcpStream,
    router: Router,
    mut stopped: watch::Receiver<bool>,
    header_read_timeout: Duration,
) {
    stream.set_nodelay(true).ok();
    let mut builder = http1::Builder::new();
    builder.timer(TokioTimer::new()).header_read_timeout(header_read_timeout);
    let mut connection = pin!(
        builder.serve_connection(TokioIo::new(stream), TowerToHyperService::new(router)).with_upgrades()
    );
    tokio::select! {
        _ = connection.as_mut() => {},
        _ = stopped.changed() => {
            connection.as_mut().graceful_shutdown();
            connection.await.ok();
        },
    }
}
