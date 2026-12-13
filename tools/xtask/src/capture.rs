use std::io::{self, Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Instant;

use crate::XtaskError;

type Bytes = Arc<Mutex<Vec<u8>>>;

#[derive(Debug)]
struct Sink(Bytes);

impl Write for Sink {
    fn write(&mut self, chunk: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).extend_from_slice(chunk);
        Ok(chunk.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Debug)]
pub struct Capture {
    bytes: Bytes,
    finished: Receiver<io::Result<()>>,
}

impl Capture {
    pub fn start(stream: Option<impl Read + Send + 'static>) -> Self {
        let bytes = Bytes::default();
        let mut sink = Sink(Arc::clone(&bytes));
        let (sender, finished) = mpsc::channel();
        thread::spawn(move || {
            let copied = stream.map_or(Ok(()), |mut stream| io::copy(&mut stream, &mut sink).map(drop));
            let _ = sender.send(copied);
        });
        Self { bytes, finished }
    }

    pub fn text(self, program: &str, until: Instant) -> Result<String, XtaskError> {
        let remaining = until.saturating_duration_since(Instant::now());
        match self.finished.recv_timeout(remaining) {
            Ok(Ok(())) | Err(RecvTimeoutError::Timeout) => {}
            Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => {
                return Err(XtaskError::OutputLost { program: program.to_owned() });
            }
        }
        let bytes = self.bytes.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}
