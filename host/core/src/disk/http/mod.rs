mod fetch;
mod ranges;
mod read;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::error::DiskError;
use super::sector::whole_sectors;
use super::segment::Segment;
use crate::handle::Handle;
use crate::platform::{Env, TransportError};
use crate::task::Notify;

pub use fetch::open_base;

pub const CHUNK_BYTES: u64 = 256 * 1024;
const MAX_REQUEST_BYTES: u64 = 4 * 1024 * 1024;
const READ_AHEAD_BYTES: u64 = 4 * 1024 * 1024;
pub const FIRST_AHEAD_CHUNKS: u64 = 4;
pub const WINDOW_GROWTH: u64 = 2;
const NO_VALIDATOR: &str = "no validator";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HttpError {
    #[error("{url}: HTTP {status}")]
    Status { url: String, status: u16 },
    #[error("{url}: the server does not support Range requests")]
    NoRangeSupport { url: String },
    #[error("{url}: {what}: HTTP {status}")]
    RangeStatus { url: String, what: String, status: u16 },
    #[error(
        "{url}: {what}: the image changed since it was opened (size {total}, {found}; opened as {opened_size}, {opened})"
    )]
    Changed { url: String, what: String, total: i64, found: String, opened_size: u64, opened: String },
    #[error("{url}: {what}: short range read")]
    ShortRead { url: String, what: String },
    #[error(transparent)]
    Transport(#[from] TransportError),
}

pub(super) fn validator_text(validator: &str) -> &str {
    if validator.is_empty() { NO_VALIDATOR } else { validator }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Chunk {
    pub buffer: Handle,
    pub offset: usize,
}

#[derive(Debug, Default)]
pub(super) struct Cache {
    pub chunks: HashMap<u64, Chunk>,
    pub pending: HashMap<u64, Notify<Result<(), HttpError>>>,
    pub ahead_end: Option<u64>,
    pub ahead_window: u64,
}

pub(super) struct Inner {
    pub env: Env,
    pub url: String,
    pub size: u64,
    pub validator: String,
    pub max_chunks: u64,
    pub ahead_max: u64,
    pub cache: RefCell<Cache>,
}

#[derive(Clone)]
pub struct HttpBase(pub(super) Rc<Inner>);

impl std::fmt::Debug for HttpBase {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HttpBase")
            .field("url", &self.0.url)
            .field("size", &self.0.size)
            .finish_non_exhaustive()
    }
}

impl HttpBase {
    #[must_use]
    pub fn size(&self) -> u64 {
        self.0.size
    }
}

#[derive(Debug, Clone)]
pub struct HttpDisk {
    base: HttpBase,
    size: u64,
}

impl HttpDisk {
    #[must_use]
    pub fn new(base: HttpBase) -> Self {
        let size = whole_sectors(base.size());
        Self { base, size }
    }

    #[must_use]
    pub const fn size(&self) -> u64 {
        self.size
    }

    pub async fn read(&self, offset: u64, segments: &[Segment]) -> Result<(), DiskError> {
        Ok(self.base.read(offset, segments).await?)
    }

    pub async fn read_head(&self, length: usize) -> Result<Vec<u8>, DiskError> {
        Ok(self.base.read_head(length).await?)
    }

    #[must_use]
    pub const fn base(&self) -> &HttpBase {
        &self.base
    }
}

#[cfg(test)]
mod tests;
