use std::{env, future::Future, io::Write, path::PathBuf};

use egress_policy::{Policy, SystemInterfaces};
use tokio::signal::unix::{SignalKind, signal};

use crate::{
    bind,
    cli::{self, Cli},
    config::ServerConfig,
    error::ServerError,
    router,
    serve::{ServeOptions, serve},
    wisp::{
        interfaces::{REFRESH_PERIOD, monitor},
        limits::Limits,
    },
};

pub async fn launch(cli: Cli) -> Result<(), ServerError> {
    let interfaces = monitor(SystemInterfaces, REFRESH_PERIOD).map_err(ServerError::Interfaces)?;
    let policy = Policy::strict().with_interfaces(interfaces);
    let (site_dir, layers_dir) = served_directories(cli.site, cli.layers)?;
    let router = router(ServerConfig { site_dir, layers_dir, policy, limits: Limits::DEFAULT })?;
    let listener = bind::bind_loopback(&cli.host, cli.port).await?;
    let shutdown = shutdown_signal()?;
    let port = listener.local_addr().map_err(ServerError::Announce)?.port();
    announce(&cli.host, port)?;
    serve(listener, router, shutdown, ServeOptions::DEFAULT).await;
    Ok(())
}

fn served_directories(
    site: Option<PathBuf>,
    layers: Option<PathBuf>,
) -> Result<(PathBuf, PathBuf), ServerError> {
    match (site, layers) {
        (Some(site), Some(layers)) => Ok((site, layers)),
        (site, layers) => {
            let program = env::current_exe().map_err(ServerError::Program)?;
            Ok((
                cli::chosen_or_beside(site, &program, cli::SITE_BESIDE_PROGRAM),
                cli::chosen_or_beside(layers, &program, cli::LAYERS_BESIDE_PROGRAM),
            ))
        }
    }
}

fn shutdown_signal() -> Result<impl Future<Output = ()> + Send + 'static, ServerError> {
    let mut interrupt = signal(SignalKind::interrupt()).map_err(ServerError::Signal)?;
    let mut terminate = signal(SignalKind::terminate()).map_err(ServerError::Signal)?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {},
            _ = terminate.recv() => {},
        }
    })
}

fn announce(host: &str, port: u16) -> Result<(), ServerError> {
    writeln!(std::io::stdout().lock(), "{}", cli::announce_line(host, port)).map_err(ServerError::Announce)
}
