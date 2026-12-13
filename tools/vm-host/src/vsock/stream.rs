use std::io::{self, Read, Write};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use host_core::{Chunk, ConnectionKey, VsockError};

use crate::events::{HostEvent, Remote};

pub const SESSION_PATIENCE: Duration = Duration::from_hours(24);
pub const SEND_QUEUE_LIMIT: usize = 1024 * 1024;

pub trait SessionReader {
    fn read_chunk(&mut self, deadline: Instant) -> Result<Option<Vec<u8>>, VsockError>;
}

pub trait SessionWriter {
    fn write_all_bytes(&self, bytes: &[u8], deadline: Instant) -> Result<(), VsockError>;
    fn close(&self);
}

pub enum VsockCommand {
    Connect {
        port: u32,
        timeout: Duration,
        chunks: Sender<Chunk>,
        reply: Sender<Result<ConnectionKey, VsockError>>,
        window: Arc<SendWindow>,
    },
    Write {
        key: ConnectionKey,
        bytes: Vec<u8>,
    },
    Consumed {
        key: ConnectionKey,
        bytes: usize,
    },
    Close {
        key: ConnectionKey,
    },
}

#[derive(Debug, Default)]
struct WindowState {
    queued: usize,
    closed: bool,
}

#[derive(Debug, Default)]
pub struct SendWindow {
    state: Mutex<WindowState>,
    changed: Condvar,
}

impl SendWindow {
    pub fn reserve(&self, bytes: usize, deadline: Instant) -> Result<(), VsockError> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        while state.queued >= SEND_QUEUE_LIMIT && !state.closed {
            let wait = deadline.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                return Err(VsockError::TimedOut);
            }
            state = self.changed.wait_timeout(state, wait).unwrap_or_else(PoisonError::into_inner).0;
        }
        if state.closed {
            return Err(VsockError::Reset);
        }
        state.queued += bytes;
        Ok(())
    }

    pub fn release(&self, bytes: usize) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.queued = state.queued.saturating_sub(bytes);
        self.changed.notify_all();
    }

    pub fn close(&self) {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).closed = true;
        self.changed.notify_all();
    }
}

impl std::fmt::Debug for VsockCommand {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("VsockCommand")
    }
}

#[derive(Debug)]
pub struct VsockStream {
    key: ConnectionKey,
    chunks: Receiver<Chunk>,
    remote: Remote,
    window: Arc<SendWindow>,
    buffered: Vec<u8>,
    at: usize,
    finished: Option<Chunk>,
}

impl VsockStream {
    #[must_use]
    pub fn new(key: ConnectionKey, chunks: Receiver<Chunk>, remote: Remote, window: Arc<SendWindow>) -> Self {
        Self { key, chunks, remote, window, buffered: Vec::new(), at: 0, finished: None }
    }

    pub fn connect(remote: &Remote, port: u32, timeout: Duration) -> Result<Self, VsockError> {
        let (chunk_sender, chunk_receiver) = std::sync::mpsc::channel();
        let (reply_sender, reply_receiver) = std::sync::mpsc::channel();
        let window = Arc::new(SendWindow::default());
        let connect = VsockCommand::Connect {
            port,
            timeout,
            chunks: chunk_sender,
            reply: reply_sender,
            window: window.clone(),
        };
        remote.send(HostEvent::Vsock(connect)).map_err(|_| VsockError::Gone)?;
        match reply_receiver.recv_timeout(timeout) {
            Ok(Ok(key)) => Ok(Self::new(key, chunk_receiver, remote.clone(), window)),
            Ok(Err(error)) => Err(error),
            Err(RecvTimeoutError::Timeout) => Err(VsockError::TimedOut),
            Err(RecvTimeoutError::Disconnected) => Err(VsockError::Gone),
        }
    }
}

impl SessionReader for VsockStream {
    fn read_chunk(&mut self, deadline: Instant) -> Result<Option<Vec<u8>>, VsockError> {
        if self.at < self.buffered.len() {
            let rest = self.buffered.split_off(self.at);
            self.buffered.clear();
            self.at = 0;
            return Ok(Some(rest));
        }
        match &self.finished {
            Some(Chunk::Reset) => return Err(VsockError::Reset),
            Some(_) => return Ok(None),
            None => {}
        }
        let wait = deadline.saturating_duration_since(Instant::now());
        match self.chunks.recv_timeout(wait) {
            Ok(Chunk::Data(bytes)) => {
                self.consumed(bytes.len());
                Ok(Some(bytes))
            }
            Ok(Chunk::Eof) => {
                self.finished = Some(Chunk::Eof);
                Ok(None)
            }
            Ok(Chunk::Reset) => {
                self.finished = Some(Chunk::Reset);
                Err(VsockError::Reset)
            }
            Err(RecvTimeoutError::Timeout) => Err(VsockError::TimedOut),
            Err(RecvTimeoutError::Disconnected) => Err(VsockError::Gone),
        }
    }
}

impl VsockStream {
    fn consumed(&self, bytes: usize) {
        let _ = self.remote.send(HostEvent::Vsock(VsockCommand::Consumed { key: self.key, bytes }));
    }

    #[must_use]
    pub fn writer(&self) -> VsockWriter {
        VsockWriter { key: self.key, remote: self.remote.clone(), window: self.window.clone() }
    }
}

#[derive(Debug, Clone)]
pub struct VsockWriter {
    key: ConnectionKey,
    remote: Remote,
    window: Arc<SendWindow>,
}

impl SessionWriter for VsockWriter {
    fn write_all_bytes(&self, bytes: &[u8], deadline: Instant) -> Result<(), VsockError> {
        self.window.reserve(bytes.len(), deadline)?;
        self.remote
            .send(HostEvent::Vsock(VsockCommand::Write { key: self.key, bytes: bytes.to_vec() }))
            .map_err(|_| VsockError::Gone)
    }

    fn close(&self) {
        let _ = self.remote.send(HostEvent::Vsock(VsockCommand::Close { key: self.key }));
    }
}

fn as_io(error: VsockError) -> io::Error {
    let kind = match error {
        VsockError::Refused(_) => io::ErrorKind::ConnectionRefused,
        VsockError::TimedOut => io::ErrorKind::TimedOut,
        VsockError::Reset => io::ErrorKind::ConnectionReset,
        VsockError::Gone => io::ErrorKind::BrokenPipe,
    };
    io::Error::new(kind, error)
}

impl Read for VsockStream {
    fn read(&mut self, target: &mut [u8]) -> io::Result<usize> {
        if self.at >= self.buffered.len() {
            match self.read_chunk(Instant::now() + SESSION_PATIENCE).map_err(as_io)? {
                Some(bytes) => {
                    self.buffered = bytes;
                    self.at = 0;
                }
                None => return Ok(0),
            }
        }
        let count = target.len().min(self.buffered.len() - self.at);
        target[..count].copy_from_slice(&self.buffered[self.at..self.at + count]);
        self.at += count;
        Ok(count)
    }
}

impl Write for VsockStream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.writer().write_all_bytes(bytes, Instant::now() + SESSION_PATIENCE).map_err(as_io)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for VsockStream {
    fn drop(&mut self) {
        let _ = self.remote.send(HostEvent::Vsock(VsockCommand::Close { key: self.key }));
    }
}
