use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::header::BLOCK_BYTES;
use super::kwsparse::KwsparseImage;
use super::segment::Segment;
use crate::platform::Guest;

const BLOCK: u64 = BLOCK_BYTES as u64;

struct Span {
    block: u64,
    start: usize,
    length: usize,
}

fn spans(offset: u64, length: usize) -> impl Iterator<Item = Span> {
    let end = offset + length as u64;
    let mut position = offset;
    std::iter::from_fn(move || {
        if position >= end {
            return None;
        }
        let block = position / BLOCK;
        let start = position - block * BLOCK;
        let span = (BLOCK - start).min(end - position);
        position += span;
        Some(Span { block, start: usize::try_from(start).ok()?, length: usize::try_from(span).ok()? })
    })
}

pub struct MemoryDisk {
    size: u64,
    guest: Rc<dyn Guest>,
    blocks: RefCell<HashMap<u64, Box<[u8; BLOCK_BYTES]>>>,
}

impl std::fmt::Debug for MemoryDisk {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("MemoryDisk").field("size", &self.size).finish_non_exhaustive()
    }
}

impl MemoryDisk {
    #[must_use]
    pub fn new(guest: Rc<dyn Guest>, template: &KwsparseImage, size: u64) -> Self {
        let mut blocks = HashMap::new();
        for (position, block) in template.indices.iter().enumerate() {
            let mut stored = Box::new([0; BLOCK_BYTES]);
            stored.copy_from_slice(template.block(position));
            blocks.insert(*block, stored);
        }
        Self { size, guest, blocks: RefCell::new(blocks) }
    }

    #[must_use]
    pub const fn size(&self) -> u64 {
        self.size
    }

    pub fn read(&self, offset: u64, segments: &[Segment]) {
        let mut position = offset;
        for segment in segments {
            self.copy_out(position, *segment);
            position += segment.length as u64;
        }
    }

    pub fn write(&self, offset: u64, segments: &[Segment]) {
        let mut position = offset;
        for segment in segments {
            self.copy_in(position, *segment);
            position += segment.length as u64;
        }
    }

    pub fn write_zeroes(&self, offset: u64, length: u64) {
        let end = offset + length;
        let mut position = offset;
        let mut blocks = self.blocks.borrow_mut();
        while position < end {
            let block = position / BLOCK;
            let start = usize::try_from(position - block * BLOCK).unwrap_or_default();
            let span = (BLOCK_BYTES - start).min(usize::try_from(end - position).unwrap_or(BLOCK_BYTES));
            if span == BLOCK_BYTES {
                blocks.remove(&block);
            } else if let Some(stored) = blocks.get_mut(&block) {
                stored[start..start + span].fill(0);
            }
            position += span as u64;
        }
    }

    fn copy_out(&self, offset: u64, segment: Segment) {
        let blocks = self.blocks.borrow();
        let mut done = 0;
        for span in spans(offset, segment.length) {
            let address = segment.address + done as u64;
            match blocks.get(&span.block) {
                Some(stored) => self.guest.store(address, &stored[span.start..span.start + span.length]),
                None => self.guest.zero(address, span.length),
            }
            done += span.length;
        }
    }

    fn copy_in(&self, offset: u64, segment: Segment) {
        let mut blocks = self.blocks.borrow_mut();
        let mut done = 0;
        for span in spans(offset, segment.length) {
            let stored = blocks.entry(span.block).or_insert_with(|| Box::new([0; BLOCK_BYTES]));
            self.guest.load(segment.address + done as u64, &mut stored[span.start..span.start + span.length]);
            done += span.length;
        }
    }
}
