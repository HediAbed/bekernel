use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::ring::{DATA_BYTES, HEADER_WORDS, RingMemory, SoundRingReader, SoundRingWriter, Word};

const ORDER: Ordering = Ordering::SeqCst;

#[derive(Debug)]
struct Shared {
    words: [AtomicI32; HEADER_WORDS],
    data: Mutex<Vec<u8>>,
}

#[derive(Debug, Clone)]
pub struct LocalRing {
    shared: Arc<Shared>,
}

pub type SoundWriter = SoundRingWriter<LocalRing>;
pub type SoundReader = SoundRingReader<LocalRing>;

impl LocalRing {
    fn new() -> Self {
        let words = std::array::from_fn(|_| AtomicI32::new(0));
        Self { shared: Arc::new(Shared { words, data: Mutex::new(vec![0; DATA_BYTES]) }) }
    }

    fn word(&self, word: Word) -> &AtomicI32 {
        &self.shared.words[word.index()]
    }

    fn data(&self) -> MutexGuard<'_, Vec<u8>> {
        self.shared.data.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl RingMemory for LocalRing {
    fn load(&self, word: Word) -> i32 {
        self.word(word).load(ORDER)
    }

    fn store(&self, word: Word, value: i32) {
        self.word(word).store(value, ORDER);
    }

    fn add(&self, word: Word, amount: i32) {
        self.word(word).fetch_add(amount, ORDER);
    }

    fn write_data(&self, offset: usize, bytes: &[u8]) {
        self.data()[offset..offset + bytes.len()].copy_from_slice(bytes);
    }

    fn read_data(&self, offset: usize, into: &mut [u8]) {
        into.copy_from_slice(&self.data()[offset..offset + into.len()]);
    }
}

#[must_use]
pub fn sound_ring() -> (SoundWriter, SoundReader) {
    let ring = LocalRing::new();
    (SoundRingWriter::new(ring.clone()), SoundRingReader::new(ring))
}
