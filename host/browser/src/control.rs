use host_core::{
    ControlMemory, ControlWord, EVENT_RING_OFFSET, EVENT_WORDS, FRAME_DATA_BYTES, FRAME_HEADER_WORDS,
    FrameSource, Handle,
};

use crate::abi;

const WORD_BYTES: usize = size_of::<i32>();
const EVENT_WORD_BYTES: usize = size_of::<f64>();
const FRAME_STATE_WORD: usize = 0;

#[derive(Debug, Clone, Copy)]
pub struct BrowserControl {
    buffer: Handle,
    own: Handle,
}

impl BrowserControl {
    #[must_use]
    pub const fn new(buffer: Handle, own: Handle) -> Self {
        Self { buffer, own }
    }
}

fn event_offset(first: usize) -> usize {
    EVENT_RING_OFFSET + first * EVENT_WORDS * EVENT_WORD_BYTES
}

impl ControlMemory for BrowserControl {
    fn load(&self, word: ControlWord) -> i32 {
        abi::load(self.buffer, word.index())
    }

    fn store(&self, word: ControlWord, value: i32) {
        abi::store(self.buffer, word.index(), value);
    }

    fn add(&self, word: ControlWord, amount: i32) {
        abi::add(self.buffer, word.index(), amount);
    }

    fn compare_exchange(&self, word: ControlWord, expected: i32, replacement: i32) -> i32 {
        abi::exchange_word(self.buffer, word.index(), expected, replacement)
    }

    fn read_events(&self, first: usize, events: &mut [f64]) {
        let mut bytes = vec![0; events.len() * EVENT_WORD_BYTES];
        abi::copy_to_memory(self.own, &mut bytes, self.buffer, event_offset(first));
        for (target, chunk) in events.iter_mut().zip(bytes.as_chunks::<EVENT_WORD_BYTES>().0) {
            *target = f64::from_le_bytes(*chunk);
        }
    }

    fn write_events(&self, first: usize, events: &[f64]) {
        let bytes: Vec<u8> = events.iter().flat_map(|word| word.to_le_bytes()).collect();
        abi::copy_from_memory(self.buffer, event_offset(first), self.own, &bytes);
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BrowserFrames {
    buffer: Handle,
    own: Handle,
}

impl BrowserFrames {
    #[must_use]
    pub const fn new(buffer: Handle, own: Handle) -> Self {
        Self { buffer, own }
    }
}

impl FrameSource for BrowserFrames {
    fn read_header(&self, header: &mut [i32; FRAME_HEADER_WORDS]) {
        let mut bytes = [0; FRAME_DATA_BYTES];
        abi::copy_to_memory(self.own, &mut bytes, self.buffer, 0);
        for (target, chunk) in header.iter_mut().zip(bytes.as_chunks::<WORD_BYTES>().0) {
            *target = i32::from_le_bytes(*chunk);
        }
    }

    fn exchange_state(&self, value: i32) -> i32 {
        abi::exchange(self.buffer, FRAME_STATE_WORD, value)
    }

    fn read_pixels(&self, offset: usize, into: &mut [u8]) {
        abi::copy_to_memory(self.own, into, self.buffer, offset);
    }
}
