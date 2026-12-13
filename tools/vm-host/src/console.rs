use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

pub trait ConsoleSink: Send {
    fn write(&mut self, bytes: &[u8]);
}

#[derive(Clone)]
pub struct Console {
    sink: Arc<Mutex<Box<dyn ConsoleSink>>>,
}

impl std::fmt::Debug for Console {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Console")
    }
}

impl Console {
    #[must_use]
    pub fn new(sink: Box<dyn ConsoleSink>) -> Self {
        Self { sink: Arc::new(Mutex::new(sink)) }
    }

    pub fn write(&self, bytes: &[u8]) {
        self.sink.lock().unwrap_or_else(PoisonError::into_inner).write(bytes);
    }
}

#[derive(Debug, Clone, Default)]
pub struct Transcript {
    text: Arc<Mutex<VecDeque<u8>>>,
}

const TRANSCRIPT_LIMIT_BYTES: usize = 4 * 1024 * 1024;

impl Transcript {
    fn append(&self, bytes: &[u8]) {
        let mut text = self.text.lock().unwrap_or_else(PoisonError::into_inner);
        text.extend(bytes);
        let excess = text.len().saturating_sub(TRANSCRIPT_LIMIT_BYTES);
        text.drain(..excess);
    }

    pub fn push_line(&self, line: &str) {
        self.append(line.as_bytes());
        self.append(b"\n");
    }

    #[must_use]
    pub fn text(&self) -> String {
        let bytes = self.text.lock().unwrap_or_else(PoisonError::into_inner);
        let (head, tail) = bytes.as_slices();
        String::from_utf8_lossy(&[head, tail].concat()).into_owned()
    }
}

#[derive(Debug)]
pub struct TranscriptSink {
    transcript: Transcript,
}

impl TranscriptSink {
    #[must_use]
    pub fn new(transcript: &Transcript) -> Self {
        Self { transcript: transcript.clone() }
    }
}

impl ConsoleSink for TranscriptSink {
    fn write(&mut self, bytes: &[u8]) {
        self.transcript.append(bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPAM_LINES: usize = 20_000;

    #[test]
    fn a_transcript_keeps_only_the_most_recent_bytes() {
        let transcript = Transcript::default();
        transcript.append(&vec![b'a'; TRANSCRIPT_LIMIT_BYTES]);
        transcript.push_line("tail");
        let text = transcript.text();
        assert_eq!(text.len(), TRANSCRIPT_LIMIT_BYTES);
        assert!(text.ends_with("tail\n"));
    }

    #[test]
    fn many_small_lines_on_a_full_transcript_keep_it_bounded_and_in_order() {
        let transcript = Transcript::default();
        transcript.append(&vec![b'a'; TRANSCRIPT_LIMIT_BYTES]);
        for line in 0..SPAM_LINES {
            transcript.push_line(&format!("line {line}"));
        }
        let text = transcript.text();
        assert_eq!(text.len(), TRANSCRIPT_LIMIT_BYTES);
        assert!(text.ends_with(&format!("line {}\n", SPAM_LINES - 1)));
        assert!(transcript.text.lock().unwrap().capacity() <= 2 * TRANSCRIPT_LIMIT_BYTES);
    }
}
