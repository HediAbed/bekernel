use crate::display::BYTES_PER_PIXEL;

pub const FRAME_HEADER_WORDS: usize = 16;
pub const FRAME_DATA_BYTES: usize = 64;
const FRAME_STATE_WORD: usize = 0;
const FRAME_SLOT_WORD: usize = 4;
const FRAME_SLOT_WORDS: usize = 4;
const FRAME_WIDTH_WORD: usize = 0;
const FRAME_HEIGHT_WORD: usize = 1;
const FRAME_SEQUENCE_WORD: usize = 2;
const FRAME_FRESH: i32 = 4;
const FRAME_SLOT_MASK: i32 = 3;
const FIRST_FRONT: usize = 0;

pub trait FrameSource {
    fn read_header(&self, header: &mut [i32; FRAME_HEADER_WORDS]);
    fn exchange_state(&self, value: i32) -> i32;
    fn read_pixels(&self, offset: usize, into: &mut [u8]);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameShape {
    pub width: u32,
    pub height: u32,
    pub sequence: i32,
}

impl FrameShape {
    #[must_use]
    pub fn bytes(self) -> usize {
        let side = |length: u32| usize::try_from(length).unwrap_or(usize::MAX);
        side(self.width).saturating_mul(side(self.height)).saturating_mul(BYTES_PER_PIXEL)
    }
}

#[derive(Debug)]
pub struct FrameReader<S> {
    source: Option<S>,
    capacity: usize,
    front: usize,
    header: [i32; FRAME_HEADER_WORDS],
}

impl<S: FrameSource> Default for FrameReader<S> {
    fn default() -> Self {
        Self { source: None, capacity: 0, front: FIRST_FRONT, header: [0; FRAME_HEADER_WORDS] }
    }
}

fn slot_word(slot: usize, word: usize) -> usize {
    FRAME_SLOT_WORD + slot * FRAME_SLOT_WORDS + word
}

impl<S: FrameSource> FrameReader<S> {
    #[must_use]
    pub const fn is_ready(&self) -> bool {
        self.source.is_some()
    }

    pub fn adopt(&mut self, source: S, capacity: usize) {
        self.source = Some(source);
        self.capacity = capacity;
        self.front = FIRST_FRONT;
        self.header = [0; FRAME_HEADER_WORDS];
    }

    pub fn acquire(&mut self) {
        let Some(source) = self.source.as_ref() else { return };
        source.read_header(&mut self.header);
        let state = self.header[FRAME_STATE_WORD];
        if state & FRAME_FRESH != 0 {
            let previous = i32::try_from(self.front).unwrap_or(0);
            let taken = source.exchange_state(previous);
            self.front = usize::try_from(taken & FRAME_SLOT_MASK).unwrap_or(FIRST_FRONT);
        }
    }

    #[must_use]
    pub fn shape(&self) -> Option<FrameShape> {
        self.source.as_ref()?;
        let word = |at: usize| self.header[slot_word(self.front, at)];
        Some(FrameShape {
            width: word(FRAME_WIDTH_WORD).cast_unsigned(),
            height: word(FRAME_HEIGHT_WORD).cast_unsigned(),
            sequence: word(FRAME_SEQUENCE_WORD),
        })
    }

    #[must_use]
    pub fn sequence(&self) -> i32 {
        self.shape().map_or(0, |shape| shape.sequence)
    }

    pub fn read(&self, shape: FrameShape, into: &mut [u8]) -> bool {
        let Some(source) = self.source.as_ref() else { return false };
        let bytes = shape.bytes();
        if bytes == 0 || bytes > self.capacity || into.len() < bytes {
            return false;
        }
        source.read_pixels(FRAME_DATA_BYTES + self.front * self.capacity, &mut into[..bytes]);
        true
    }
}

#[cfg(test)]
mod tests;
