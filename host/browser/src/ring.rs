use host_core::{HEADER_BYTES, Handle, RingMemory, Word};

use crate::abi;

#[derive(Debug, Clone, Copy)]
pub struct SharedRing {
    ring: Handle,
    own: Handle,
}

impl SharedRing {
    #[must_use]
    pub const fn new(ring: Handle, own: Handle) -> Self {
        Self { ring, own }
    }
}

impl RingMemory for SharedRing {
    fn load(&self, word: Word) -> i32 {
        abi::load(self.ring, word.index())
    }

    fn store(&self, word: Word, value: i32) {
        abi::store(self.ring, word.index(), value);
    }

    fn add(&self, word: Word, amount: i32) {
        abi::add(self.ring, word.index(), amount);
    }

    fn write_data(&self, offset: usize, bytes: &[u8]) {
        abi::copy_from_memory(self.ring, HEADER_BYTES + offset, self.own, bytes);
    }

    fn read_data(&self, offset: usize, into: &mut [u8]) {
        abi::copy_to_memory(self.own, into, self.ring, HEADER_BYTES + offset);
    }
}
