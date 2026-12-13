use host_core::{Control, DATA_OFFSET, Handle, RingWords, WORD_BYTES};

use crate::abi::{self, Bridge};

#[derive(Debug, Clone, Copy)]
pub struct BrowserRing {
    bridge: Bridge,
    capacity: usize,
}

fn word_address(word: Control) -> usize {
    word.index() * WORD_BYTES
}

impl BrowserRing {
    #[must_use]
    pub fn new(bridge: Bridge, ring: Handle) -> Self {
        let bytes = usize::try_from(abi::length_of(ring)).unwrap_or_default();
        Self { bridge, capacity: bytes.saturating_sub(DATA_OFFSET) }
    }
}

impl RingWords for BrowserRing {
    fn capacity(&self) -> usize {
        self.capacity
    }

    fn load(&self, word: Control) -> i32 {
        self.bridge.ring_load(word_address(word))
    }

    fn compare_exchange(&self, word: Control, expected: i32, replacement: i32) -> i32 {
        self.bridge.ring_compare_exchange(word_address(word), expected, replacement)
    }

    fn add(&self, word: Control, amount: i32) {
        self.bridge.ring_add(word_address(word), amount);
    }

    fn notify(&self, word: Control) {
        self.bridge.ring_notify(word_address(word));
    }

    fn wait(&self, word: Control, expected: i32, timeout_ms: u32) {
        self.bridge.ring_wait(word_address(word), expected, timeout_ms);
    }

    fn store_length(&self, record_at: usize, length: i32) {
        self.bridge.ring_store(DATA_OFFSET + record_at, length);
    }

    fn copy_record(&self, data_at: usize, source_at: usize, length: usize) {
        self.bridge.guest_to_ring(DATA_OFFSET + data_at, source_at, length);
    }
}
