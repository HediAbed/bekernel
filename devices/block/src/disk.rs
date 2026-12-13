use crate::request::{Operation, Segment};
use crate::wire::{put_u32, put_u64, u32_at, u64_at};

pub const FACTS_BYTES: usize = 20;
pub const INFO_BYTES: usize = 16;
pub const FLAG_READ_ONLY: u32 = 1;
pub const FLAG_FLUSH: u32 = 2;
pub const FLAG_DISCARD: u32 = 4;
pub const FLAG_WRITE_ZEROES: u32 = 8;
pub const DEFAULT_BLOCK_SIZE: u32 = 512;
const FLAGS_AT: usize = 8;
const BLOCK_SIZE_AT: usize = 12;
const TRAITS_AT: usize = 16;
const TRAIT_READ_ONLY: u32 = 1;
const TRAIT_HAS_BLOCK_SIZE: u32 = 2;
const STARTED_DONE: u32 = 0;
const STARTED_PENDING: u32 = 1;
const STARTED_UNSUPPORTED: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskFacts {
    pub size: u64,
    pub flags: u32,
    pub read_only: bool,
    pub block_size: Option<u32>,
}

impl DiskFacts {
    #[must_use]
    pub fn decode(raw: &[u8; FACTS_BYTES]) -> Self {
        let traits = u32_at(raw, TRAITS_AT);
        Self {
            size: u64_at(raw, 0),
            flags: u32_at(raw, FLAGS_AT),
            read_only: traits & TRAIT_READ_ONLY != 0,
            block_size: (traits & TRAIT_HAS_BLOCK_SIZE != 0).then(|| u32_at(raw, BLOCK_SIZE_AT)),
        }
    }

    #[must_use]
    pub fn info(&self) -> [u8; INFO_BYTES] {
        let flags = if self.read_only { self.flags | FLAG_READ_ONLY } else { self.flags };
        let mut info = [0; INFO_BYTES];
        put_u64(&mut info, 0, self.size);
        put_u32(&mut info, FLAGS_AT, flags);
        put_u32(&mut info, BLOCK_SIZE_AT, self.block_size.unwrap_or(DEFAULT_BLOCK_SIZE));
        info
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Job<'a> {
    pub device: u32,
    pub operation: Operation,
    pub request: u64,
    pub offset: u64,
    pub bytes: u64,
    pub segments: &'a [Segment],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Started {
    Done,
    Pending,
    Unsupported,
    Failed,
}

impl Started {
    #[must_use]
    pub const fn from_code(code: u32) -> Self {
        match code {
            STARTED_DONE => Self::Done,
            STARTED_PENDING => Self::Pending,
            STARTED_UNSUPPORTED => Self::Unsupported,
            _ => Self::Failed,
        }
    }
}

pub trait Backend {
    fn facts(&mut self, device: u32) -> Option<DiskFacts>;
    fn guest_bytes(&mut self) -> u64;
    fn start(&mut self, job: &Job<'_>) -> Started;
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: u64 = 0x0000_0123_4567_8000;
    const FLAGS: u32 = 0b1110;
    const BLOCK_SIZE: u32 = 4096;
    const GARBAGE_CODE: u32 = 77;

    fn raw(read_only: bool, block_size: Option<u32>) -> [u8; FACTS_BYTES] {
        let mut raw = [0; FACTS_BYTES];
        put_u64(&mut raw, 0, SIZE);
        put_u32(&mut raw, FLAGS_AT, FLAGS);
        put_u32(&mut raw, BLOCK_SIZE_AT, block_size.unwrap_or(0));
        let traits =
            u32::from(read_only) * TRAIT_READ_ONLY + u32::from(block_size.is_some()) * TRAIT_HAS_BLOCK_SIZE;
        put_u32(&mut raw, TRAITS_AT, traits);
        raw
    }

    #[test]
    fn decodes_what_the_glue_writes() {
        let facts = DiskFacts::decode(&raw(true, Some(BLOCK_SIZE)));
        assert_eq!(
            facts,
            DiskFacts { size: SIZE, flags: FLAGS, read_only: true, block_size: Some(BLOCK_SIZE) }
        );
        let plain = DiskFacts::decode(&raw(false, None));
        assert_eq!(plain, DiskFacts { size: SIZE, flags: FLAGS, read_only: false, block_size: None });
    }

    #[test]
    fn tells_a_block_size_of_zero_from_none() {
        assert_eq!(DiskFacts::decode(&raw(false, Some(0))).block_size, Some(0));
    }

    #[test]
    fn describes_a_disk_in_the_layout_the_kernel_reads() {
        let facts = DiskFacts { size: SIZE, flags: FLAGS, read_only: false, block_size: Some(BLOCK_SIZE) };
        let info = facts.info();
        assert_eq!(u64_at(&info, 0), SIZE);
        assert_eq!(u32_at(&info, FLAGS_AT), FLAGS);
        assert_eq!(u32_at(&info, BLOCK_SIZE_AT), BLOCK_SIZE);
    }

    #[test]
    fn marks_a_read_only_disk_and_defaults_the_block_size() {
        let facts = DiskFacts { size: SIZE, flags: FLAGS, read_only: true, block_size: None };
        let info = facts.info();
        assert_eq!(u32_at(&info, FLAGS_AT), FLAGS | FLAG_READ_ONLY);
        assert_eq!(u32_at(&info, BLOCK_SIZE_AT), DEFAULT_BLOCK_SIZE);
    }

    #[test]
    fn reads_the_codes_the_glue_answers_a_start_with() {
        assert_eq!(Started::from_code(0), Started::Done);
        assert_eq!(Started::from_code(1), Started::Pending);
        assert_eq!(Started::from_code(2), Started::Unsupported);
        assert_eq!(Started::from_code(GARBAGE_CODE), Started::Failed);
    }
}
