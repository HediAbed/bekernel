use host_core::{Control, DATA_OFFSET, Handle, ReaderWords, WORD_BYTES};

use crate::abi;

#[derive(Debug, Clone, Copy)]
pub struct BrowserConsoleReader {
    ring: Handle,
    own: Handle,
    capacity: usize,
}

impl BrowserConsoleReader {
    #[must_use]
    pub fn new(ring: Handle, own: Handle) -> Self {
        let bytes = usize::try_from(abi::length_of(ring)).unwrap_or_default();
        Self { ring, own, capacity: bytes.saturating_sub(DATA_OFFSET) }
    }
}

impl ReaderWords for BrowserConsoleReader {
    fn capacity(&self) -> usize {
        self.capacity
    }

    fn load(&self, word: Control) -> i32 {
        abi::load(self.ring, word.index())
    }

    fn store(&self, word: Control, value: i32) {
        abi::store(self.ring, word.index(), value);
    }

    fn compare_exchange(&self, word: Control, expected: i32, replacement: i32) -> i32 {
        abi::exchange_word(self.ring, word.index(), expected, replacement)
    }

    fn notify(&self, word: Control) {
        abi::notify_word(self.ring, word.index());
    }

    fn wait(&self, word: Control, expected: i32, timeout_ms: u32) {
        abi::wait_word(self.ring, word.index(), expected, f64::from(timeout_ms));
    }

    fn record_length(&self, record_at: usize) -> i32 {
        abi::load(self.ring, (DATA_OFFSET + record_at) / WORD_BYTES)
    }

    fn read(&self, at: usize, into: &mut [u8]) {
        abi::copy_to_memory(self.own, into, self.ring, DATA_OFFSET + at);
    }

    fn zero(&self, at: usize, length: usize) {
        abi::zero_fill(self.ring, DATA_OFFSET + at, length);
    }
}
