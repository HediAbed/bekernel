use std::io;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum BrowserError {
    #[error("the browser {program} cannot be started: {source}")]
    Launch { program: String, source: io::Error },
    #[error("the browser did not start:\n{output}")]
    StartTimedOut { output: String },
    #[error("the browser exited before it listened:\n{output}")]
    ExitedEarly { output: String },
    #[error("the browser refused its debugging connection: {0}")]
    Connect(String),
    #[error("{0}")]
    ConnectionLost(String),
    #[error("{method}: {message}")]
    Call { method: String, message: String },
    #[error("{method}: the browser did not answer in time")]
    CallTimedOut { method: String },
    #[error("the page could not evaluate: {0}")]
    Evaluate(String),
    #[error("the browser sent something unexpected: {0}")]
    Protocol(String),
    #[error("{0}")]
    Scenario(String),
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("the server cannot be started: {0}")]
    ServerLaunch(io::Error),
    #[error("the server exited with {status}: {output}")]
    ServerExited { status: String, output: String },
    #[error("the server did not announce its address")]
    ServerUnannounced,
    #[error("the server announced {0:?} instead of an address")]
    ServerAnnouncement(String),
    #[error("the server did not answer at {url}")]
    ServerSilent { url: String },
    #[error("{path} is not a layer manifest: {source}")]
    LayerManifest { path: PathBuf, source: serde_json::Error },
    #[error("the report cannot be written: {0}")]
    Report(serde_json::Error),
}

impl BrowserError {
    pub fn io(path: impl Into<PathBuf>) -> impl FnOnce(io::Error) -> Self {
        let path = path.into();
        move |source| Self::Io { path, source }
    }

    pub fn scenario(failure: impl Into<String>) -> Self {
        Self::Scenario(failure.into())
    }
}

pub type Outcome<T> = Result<T, BrowserError>;
