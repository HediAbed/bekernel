use std::sync::{Arc, Mutex, PoisonError};

use crate::console::Console;

#[derive(Debug, Clone, Default)]
pub struct StderrTail {
    tail: Arc<Mutex<host_core::StderrTail>>,
}

impl StderrTail {
    pub fn push(&self, bytes: &[u8]) {
        self.tail.lock().unwrap_or_else(PoisonError::into_inner).push(bytes);
    }

    #[must_use]
    pub fn text(&self) -> String {
        self.tail.lock().unwrap_or_else(PoisonError::into_inner).text().to_owned()
    }
}

#[derive(Debug, Clone)]
pub struct Streams {
    pub console: Console,
    pub stderr: StderrTail,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_the_last_characters_and_never_cuts_one() {
        let tail = StderrTail::default();
        tail.push("é".repeat(host_core::STDERR_TAIL_CHARS).as_bytes());
        tail.push(b"end");
        let text = tail.text();
        assert_eq!(text.chars().count(), host_core::STDERR_TAIL_CHARS);
        assert!(text.ends_with("end"));
        assert!(text.starts_with('é'));
    }
}
