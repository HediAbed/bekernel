use device_kit::GuestFault;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Buffer {
    pub address: u64,
    pub length: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chain {
    pub head: u16,
    pub readable: Vec<Buffer>,
    pub writable: Vec<Buffer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PopError {
    #[error("head {head} out of range")]
    HeadOutOfRange { head: u16 },
    #[error("descriptor loop at {head}")]
    DescriptorLoop { head: u16 },
    #[error("indirect descriptor (not negotiated)")]
    IndirectDescriptor,
    #[error("buffer {address:#x}+{length} outside memory")]
    BufferOutsideMemory { address: u64, length: u32 },
    #[error("readable descriptor after a writable one")]
    ReadableAfterWritable,
    #[error("next {next} out of range")]
    NextOutOfRange { next: u16 },
    #[error("chain of {bytes} bytes is longer than {limit}")]
    ChainTooLong { bytes: u64, limit: u64 },
    #[error("ring outside memory")]
    Ring(#[from] GuestFault),
}

impl Chain {
    #[must_use]
    pub fn new(head: u16) -> Self {
        Self { head, readable: Vec::new(), writable: Vec::new() }
    }

    pub fn attach(&mut self, buffer: Buffer, writable: bool) -> Result<(), PopError> {
        if writable {
            self.writable.push(buffer);
        } else if self.writable.is_empty() {
            self.readable.push(buffer);
        } else {
            return Err(PopError::ReadableAfterWritable);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUFFER: Buffer = Buffer { address: 0, length: 4 };

    #[test]
    fn keeps_readable_buffers_before_writable_ones() {
        let mut chain = Chain::new(3);
        chain.attach(BUFFER, false).unwrap();
        chain.attach(BUFFER, true).unwrap();
        chain.attach(BUFFER, true).unwrap();
        assert_eq!((chain.readable.len(), chain.writable.len()), (1, 2));
    }

    #[test]
    fn refuses_a_readable_buffer_after_a_writable_one() {
        let mut chain = Chain::new(0);
        chain.attach(BUFFER, true).unwrap();
        assert_eq!(chain.attach(BUFFER, false), Err(PopError::ReadableAfterWritable));
    }
}
