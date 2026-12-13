mod format;
mod io;
mod pieces;

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use super::error::DiskError;
use super::flush::FlushTracker;
use super::header::{HEADER_BYTES, OpfsHeader, decode_header};
use super::locks::Locks;
use crate::handle::Handle;
use crate::platform::{Env, FileError, FileErrorKind};

const MIB: u64 = 1_048_576;
pub const EXTENT_BYTES: u64 = 8 * MIB;
pub const DEFAULT_MAX_OPEN: usize = 128;
pub const DEFAULT_WAIT_MS: u64 = 5000;
const META_FILE: &str = "meta";
const EXTENT_PREFIX: char = 'e';
const RETRY_DELAY_MS: u64 = 100;

pub type ErrorSink = Rc<dyn Fn(&DiskError)>;

#[derive(Clone)]
pub struct OpfsOptions {
    pub name: String,
    pub wait_ms: u64,
    pub max_open: usize,
    pub on_error: ErrorSink,
}

impl OpfsOptions {
    #[must_use]
    pub fn new(name: impl Into<String>, on_error: ErrorSink) -> Self {
        Self { name: name.into(), wait_ms: DEFAULT_WAIT_MS, max_open: DEFAULT_MAX_OPEN, on_error }
    }
}

impl std::fmt::Debug for OpfsOptions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("OpfsOptions").field("name", &self.name).finish_non_exhaustive()
    }
}

#[derive(Debug)]
struct State {
    meta: Option<Handle>,
    header: Option<OpfsHeader>,
    complete: bool,
    extent: u64,
    size: u64,
    present: HashSet<u64>,
    open: Vec<(u64, Handle)>,
    dirty: HashSet<u64>,
    detached: bool,
}

struct Inner {
    env: Env,
    name: String,
    dir: Handle,
    max_open: usize,
    on_error: ErrorSink,
    locks: Locks,
    flushes: FlushTracker,
    state: RefCell<State>,
}

#[derive(Clone)]
pub struct OpfsDisk(Rc<Inner>);

impl std::fmt::Debug for OpfsDisk {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("OpfsDisk").field("name", &self.0.name).finish_non_exhaustive()
    }
}

fn extent_number(name: &str) -> Option<u64> {
    let digits = name.strip_prefix(EXTENT_PREFIX)?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

pub(super) fn disk_error(error: FileError, file: &str) -> DiskError {
    if error.kind == FileErrorKind::InUse {
        DiskError::InUse(format!("{file}: open elsewhere"))
    } else {
        error.into()
    }
}

fn read_all(
    files: &dyn crate::platform::Files,
    file: Handle,
    target: &mut [u8],
    at: u64,
) -> Result<usize, FileError> {
    let mut total = 0;
    while total < target.len() {
        let count = files.read(file, at + total as u64, &mut target[total..])?;
        if count == 0 {
            break;
        }
        total += count;
    }
    Ok(total)
}

impl OpfsDisk {
    pub async fn open(env: &Env, dir: Handle, options: OpfsOptions) -> Result<Self, DiskError> {
        let meta = open_meta(env, dir, &options).await?;
        match Self::read_state(env, dir, meta).await {
            Ok((header, names)) => Ok(Self::from_parts(env, dir, meta, header, &names, options)),
            Err(error) => {
                let _ = env.files.close(meta);
                Err(error)
            }
        }
    }

    async fn read_state(
        env: &Env,
        dir: Handle,
        meta: Handle,
    ) -> Result<(Option<OpfsHeader>, Vec<String>), DiskError> {
        let mut head = vec![0; HEADER_BYTES];
        let length = read_all(env.files.as_ref(), meta, &mut head, 0)?;
        let names = env.files.list(dir).await?;
        Ok((decode_header(&head[..length]), names))
    }

    fn from_parts(
        env: &Env,
        dir: Handle,
        meta: Handle,
        header: Option<OpfsHeader>,
        names: &[String],
        options: OpfsOptions,
    ) -> Self {
        let complete = header.as_ref().is_some_and(|header| header.complete);
        let extent = header.as_ref().map_or(EXTENT_BYTES, |header| header.extent);
        let size = header.as_ref().filter(|_| complete).map_or(0, |header| header.size);
        let present = names.iter().filter_map(|name| extent_number(name)).collect();
        let state = State {
            meta: Some(meta),
            header,
            complete,
            extent,
            size,
            present,
            open: Vec::new(),
            dirty: HashSet::new(),
            detached: false,
        };
        Self(Rc::new(Inner {
            env: env.clone(),
            name: options.name,
            dir,
            max_open: options.max_open.max(1),
            on_error: options.on_error,
            locks: Locks::default(),
            flushes: FlushTracker::default(),
            state: RefCell::new(state),
        }))
    }

    #[must_use]
    pub fn size(&self) -> u64 {
        self.0.state.borrow().size
    }

    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.0.state.borrow().complete
    }

    #[must_use]
    pub fn header(&self) -> Option<OpfsHeader> {
        self.0.state.borrow().header.clone()
    }

    #[must_use]
    pub fn identity(&self) -> Option<String> {
        let state = self.0.state.borrow();
        state.header.as_ref().filter(|_| state.complete).map(|header| header.identity.clone())
    }

    #[must_use]
    pub fn is_persistent(&self) -> bool {
        let state = self.0.state.borrow();
        !state.detached && state.complete
    }

    #[must_use]
    pub fn flushes_started(&self) -> u64 {
        self.0.flushes.started()
    }

    pub async fn when_flushed(&self, after: u64) {
        self.0.flushes.when_flushed(after).await;
    }

    pub async fn settled(&self) {
        self.0.locks.drained(self.0.locks.mark()).await;
    }

    fn check(&self) -> Result<(), DiskError> {
        let state = self.0.state.borrow();
        let disk = || self.0.name.clone();
        if state.detached {
            return Err(DiskError::Detached { disk: disk() });
        }
        if !state.complete {
            return Err(DiskError::NotFormatted { disk: disk() });
        }
        Ok(())
    }

    fn fail(&self, error: &DiskError) {
        self.0.env.runtime.log(&format!("[host] {}: {}: {error}", self.0.name, error.name()));
        (self.0.on_error)(error);
    }

    fn reporting<T>(&self, result: Result<T, DiskError>) -> Result<T, DiskError> {
        if let Err(error) = &result {
            self.fail(error);
        }
        result
    }
}

async fn open_meta(env: &Env, dir: Handle, options: &OpfsOptions) -> Result<Handle, DiskError> {
    let until = env.runtime.now_ms() + options.wait_ms;
    loop {
        match env.files.open(dir, META_FILE, true).await {
            Ok(meta) => return Ok(meta),
            Err(error) if error.kind == FileErrorKind::InUse => {
                if env.runtime.now_ms() >= until {
                    return Err(DiskError::InUse(format!(
                        "{} is in use (open in another tab or worker)",
                        options.name
                    )));
                }
                env.runtime.sleep(RETRY_DELAY_MS).await;
            }
            Err(error) => return Err(disk_error(error, META_FILE)),
        }
    }
}

#[cfg(test)]
mod tests;
