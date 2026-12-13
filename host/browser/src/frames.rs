use host_core::{FrameMemory, Handle};

use crate::abi;

#[derive(Debug)]
pub struct SharedFrames {
    buffer: Handle,
    own: Handle,
}

impl SharedFrames {
    #[must_use]
    pub fn allocate(own: Handle, length: usize) -> Self {
        Self { buffer: abi::new_shared_buffer(length), own }
    }

    #[must_use]
    pub const fn handle(&self) -> Handle {
        self.buffer
    }
}

impl Drop for SharedFrames {
    fn drop(&mut self) {
        abi::release(self.buffer);
    }
}

impl FrameMemory for SharedFrames {
    fn store(&self, word: usize, value: i32) {
        abi::store(self.buffer, word, value);
    }

    fn exchange(&self, word: usize, value: i32) -> i32 {
        abi::exchange(self.buffer, word, value)
    }

    fn write(&self, offset: usize, bytes: &[u8]) {
        abi::copy_from_memory(self.buffer, offset, self.own, bytes);
    }
}
