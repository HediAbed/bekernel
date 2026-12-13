use super::{BYTES_PER_PIXEL, DisplayMode, DisplayModel};

const FRAME_DATA_BYTES: usize = 64;
const FRAME_SLOTS: usize = 3;
const FRAME_STATE_WORD: usize = 0;
const FRAME_SLOT_WORD: usize = 4;
const FRAME_SLOT_WORDS: usize = 4;
const FRAME_WIDTH_WORD: usize = 0;
const FRAME_HEIGHT_WORD: usize = 1;
const FRAME_SEQUENCE_WORD: usize = 2;
const FRAME_FRESH: i32 = 4;
const FRAME_SLOT_MASK: i32 = 3;
const FIRST_MIDDLE: i32 = 1;
const FIRST_BACK: usize = 2;

pub trait FrameMemory {
    fn store(&self, word: usize, value: i32);
    fn exchange(&self, word: usize, value: i32) -> i32;
    fn write(&self, offset: usize, bytes: &[u8]);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum FrameServed {
    Waiting = 0,
    NoScreen = 1,
    NotDue = 2,
    Served = 3,
}

#[derive(Debug)]
pub struct FramePublisher<M> {
    memory: Option<M>,
    capacity: usize,
    back: usize,
    published: i32,
    sent_ran: Option<u64>,
    sent_generation: Option<u64>,
}

impl<M> Default for FramePublisher<M> {
    fn default() -> Self {
        Self {
            memory: None,
            capacity: 0,
            back: FIRST_BACK,
            published: 0,
            sent_ran: None,
            sent_generation: None,
        }
    }
}

fn bytes_of(mode: DisplayMode) -> usize {
    let side = |length: u32| usize::try_from(length).unwrap_or(usize::MAX);
    side(mode.width).saturating_mul(side(mode.height)).saturating_mul(BYTES_PER_PIXEL)
}

fn slot_word(slot: usize, word: usize) -> usize {
    FRAME_SLOT_WORD + slot * FRAME_SLOT_WORDS + word
}

fn word_of(value: u32) -> i32 {
    i32::from_ne_bytes(value.to_ne_bytes())
}

fn buffer_bytes(capacity: usize) -> usize {
    FRAME_DATA_BYTES.saturating_add(FRAME_SLOTS.saturating_mul(capacity))
}

impl<M: FrameMemory> FramePublisher<M> {
    #[must_use]
    pub const fn memory(&self) -> Option<&M> {
        self.memory.as_ref()
    }

    #[must_use]
    pub fn adopt_mode(&mut self, mode: DisplayMode, allocate: impl FnOnce(usize) -> M) -> Option<usize> {
        let needed = bytes_of(mode);
        if self.memory.is_some() && needed <= self.capacity {
            return None;
        }
        let memory = allocate(buffer_bytes(needed));
        memory.store(FRAME_STATE_WORD, FIRST_MIDDLE);
        for slot in 0..FRAME_SLOTS {
            memory.store(slot_word(slot, FRAME_SEQUENCE_WORD), self.published);
        }
        self.memory = Some(memory);
        self.capacity = needed;
        self.back = FIRST_BACK;
        self.sent_ran = None;
        Some(needed)
    }

    pub fn serve(&mut self, screen: Option<&dyn DisplayModel>, running: bool, ran: u64) -> FrameServed {
        let Some(screen) = screen else { return FrameServed::NoScreen };
        let Some(mode) = screen.mode() else { return FrameServed::NoScreen };
        if self.memory.is_none() {
            return FrameServed::Waiting;
        }
        let generation = screen.changes();
        let due = running || self.sent_ran != Some(ran) || self.sent_generation != Some(generation);
        if !due {
            return FrameServed::NotDue;
        }
        self.publish(screen, mode);
        self.sent_ran = Some(ran);
        self.sent_generation = Some(generation);
        FrameServed::Served
    }

    fn publish(&mut self, screen: &dyn DisplayModel, mode: DisplayMode) {
        let (Some(memory), Some(scanout)) = (self.memory.as_ref(), screen.scanout()) else { return };
        let row = bytes_of(DisplayMode { width: mode.width, height: 1 });
        let bytes = row.saturating_mul(usize::try_from(mode.height).unwrap_or(usize::MAX));
        if bytes > self.capacity || scanout.pixels.len() < bytes {
            return;
        }
        let at = FRAME_DATA_BYTES + self.back * self.capacity;
        if scanout.stride == u64::try_from(row).unwrap_or(u64::MAX) {
            memory.write(at, &scanout.pixels[..bytes]);
        } else {
            Self::write_rows(memory, at, scanout, row);
        }
        self.published = self.published.wrapping_add(1);
        memory.store(slot_word(self.back, FRAME_WIDTH_WORD), word_of(mode.width));
        memory.store(slot_word(self.back, FRAME_HEIGHT_WORD), word_of(mode.height));
        memory.store(slot_word(self.back, FRAME_SEQUENCE_WORD), self.published);
        let front = memory.exchange(FRAME_STATE_WORD, i32::try_from(self.back).unwrap_or(0) | FRAME_FRESH);
        self.back = usize::try_from(front & FRAME_SLOT_MASK).unwrap_or(FIRST_BACK);
    }

    fn write_rows(memory: &M, at: usize, scanout: super::Scanout<'_>, row: usize) {
        let stride = usize::try_from(scanout.stride).unwrap_or(usize::MAX);
        let rows = usize::try_from(scanout.mode.height).unwrap_or(0);
        for line in 0..rows {
            let from = line.saturating_mul(stride);
            if let Some(source) = scanout.pixels.get(from..from.saturating_add(row)) {
                memory.write(at + line * row, source);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::display::Scanout;

    const WIDTH: u32 = 4;
    const HEIGHT: u32 = 2;
    const FRAME_BYTES: usize = 32;
    const WORDS: usize = 16;
    const GENERATION: u64 = 7;

    #[derive(Debug, Default)]
    struct Shared {
        words: RefCell<Vec<i32>>,
        bytes: RefCell<Vec<u8>>,
    }

    #[derive(Debug, Clone, Default)]
    struct Memory(Rc<Shared>);

    impl FrameMemory for Memory {
        fn store(&self, word: usize, value: i32) {
            self.0.words.borrow_mut()[word] = value;
        }

        fn exchange(&self, word: usize, value: i32) -> i32 {
            std::mem::replace(&mut self.0.words.borrow_mut()[word], value)
        }

        fn write(&self, offset: usize, bytes: &[u8]) {
            self.0.bytes.borrow_mut()[offset..offset + bytes.len()].copy_from_slice(bytes);
        }
    }

    impl Memory {
        fn allocated(length: usize) -> Self {
            let memory = Self::default();
            *memory.0.words.borrow_mut() = vec![0; WORDS];
            *memory.0.bytes.borrow_mut() = vec![0; length];
            memory
        }

        fn front(&self) -> usize {
            let state = self.0.words.borrow()[FRAME_STATE_WORD];
            usize::try_from(state & FRAME_SLOT_MASK).unwrap()
        }

        fn is_fresh(&self) -> bool {
            self.0.words.borrow()[FRAME_STATE_WORD] & FRAME_FRESH != 0
        }

        fn sequence_of(&self, slot: usize) -> i32 {
            self.0.words.borrow()[slot_word(slot, FRAME_SEQUENCE_WORD)]
        }

        fn size_of(&self, slot: usize) -> (i32, i32) {
            let words = self.0.words.borrow();
            (words[slot_word(slot, FRAME_WIDTH_WORD)], words[slot_word(slot, FRAME_HEIGHT_WORD)])
        }

        fn frame_in(&self, slot: usize, capacity: usize) -> Vec<u8> {
            let at = FRAME_DATA_BYTES + slot * capacity;
            self.0.bytes.borrow()[at..at + capacity].to_vec()
        }
    }

    struct Screen {
        mode: Option<DisplayMode>,
        stride: u64,
        changes: u64,
        pixels: Vec<u8>,
    }

    impl DisplayModel for Screen {
        fn mode(&self) -> Option<DisplayMode> {
            self.mode
        }

        fn changes(&self) -> u64 {
            self.changes
        }

        fn scanout(&self) -> Option<Scanout<'_>> {
            Some(Scanout { mode: self.mode?, stride: self.stride, pixels: &self.pixels })
        }

        fn set_dpi(&mut self, _: Option<f64>) {}

        fn set_size(&mut self, _: crate::display::DisplaySize) {}

        fn resize(&mut self, _: crate::display::DisplaySize) -> bool {
            false
        }
    }

    fn mode() -> DisplayMode {
        DisplayMode { width: WIDTH, height: HEIGHT }
    }

    fn screen(fill: u8) -> Screen {
        Screen {
            mode: Some(mode()),
            stride: u64::from(WIDTH) * 4,
            changes: GENERATION,
            pixels: vec![fill; FRAME_BYTES],
        }
    }

    fn publisher() -> (FramePublisher<Memory>, Memory) {
        let mut publisher = FramePublisher::default();
        assert_eq!(publisher.adopt_mode(mode(), Memory::allocated), Some(FRAME_BYTES));
        let memory = publisher.memory().unwrap().clone();
        (publisher, memory)
    }

    #[test]
    fn allocates_three_slots_of_the_mode_and_starts_with_the_middle_one_in_front() {
        let allocated = std::cell::Cell::new(0);
        let mut publisher: FramePublisher<Memory> = FramePublisher::default();
        let capacity = publisher.adopt_mode(mode(), |length| {
            allocated.set(length);
            Memory::allocated(length)
        });
        assert_eq!(capacity, Some(FRAME_BYTES));
        assert_eq!(allocated.get(), FRAME_DATA_BYTES + FRAME_SLOTS * FRAME_BYTES);
        let memory = publisher.memory().unwrap();
        assert_eq!((memory.front(), memory.is_fresh()), (1, false));
    }

    #[test]
    fn keeps_its_buffer_for_a_mode_that_fits_and_replaces_it_for_a_larger_one() {
        let (mut publisher, _) = publisher();
        assert_eq!(publisher.adopt_mode(DisplayMode { width: 2, height: 2 }, Memory::allocated), None);
        assert_eq!(publisher.adopt_mode(mode(), Memory::allocated), None);
        let taller = DisplayMode { width: WIDTH, height: HEIGHT + 1 };
        assert_eq!(publisher.adopt_mode(taller, Memory::allocated), Some(FRAME_BYTES + 16));
    }

    #[test]
    fn a_published_frame_lands_in_the_back_slot_and_becomes_the_fresh_front() {
        let (mut publisher, memory) = publisher();
        assert_eq!(publisher.serve(Some(&screen(9)), false, 1), FrameServed::Served);
        assert_eq!((memory.front(), memory.is_fresh()), (2, true));
        assert_eq!(memory.frame_in(2, FRAME_BYTES), vec![9; FRAME_BYTES]);
        assert_eq!((memory.size_of(2), memory.sequence_of(2)), ((4, 2), 1));
    }

    #[test]
    fn the_next_frame_takes_the_slot_the_page_last_gave_back() {
        let (mut publisher, memory) = publisher();
        publisher.serve(Some(&screen(1)), true, 1);
        publisher.serve(Some(&screen(2)), true, 2);
        assert_eq!(memory.front(), 1);
        assert_eq!(memory.frame_in(1, FRAME_BYTES), vec![2; FRAME_BYTES]);
        assert_eq!(memory.sequence_of(1), 2);
    }

    #[test]
    fn a_frame_is_not_due_until_the_machine_ran_or_the_screen_changed() {
        let (mut publisher, _) = publisher();
        assert_eq!(publisher.serve(Some(&screen(1)), false, 5), FrameServed::Served);
        assert_eq!(publisher.serve(Some(&screen(1)), false, 5), FrameServed::NotDue);
        assert_eq!(publisher.serve(Some(&screen(1)), false, 6), FrameServed::Served);
        assert_eq!(publisher.serve(Some(&screen(1)), true, 6), FrameServed::Served);
        let mut changed = screen(1);
        changed.changes += 1;
        assert_eq!(publisher.serve(Some(&changed), false, 6), FrameServed::Served);
    }

    #[test]
    fn a_new_buffer_makes_the_next_frame_due_and_keeps_counting_sequences() {
        let (mut publisher, _) = publisher();
        publisher.serve(Some(&screen(1)), false, 5);
        publisher.adopt_mode(DisplayMode { width: WIDTH, height: HEIGHT + 1 }, Memory::allocated).unwrap();
        let memory = publisher.memory().unwrap().clone();
        assert_eq!((memory.sequence_of(0), memory.sequence_of(1), memory.sequence_of(2)), (1, 1, 1));
        let taller = Screen {
            mode: Some(DisplayMode { width: WIDTH, height: HEIGHT + 1 }),
            pixels: vec![3; 48],
            ..screen(0)
        };
        assert_eq!(publisher.serve(Some(&taller), false, 5), FrameServed::Served);
        assert_eq!(memory.sequence_of(2), 2);
    }

    #[test]
    fn says_why_nothing_was_served() {
        let mut publisher: FramePublisher<Memory> = FramePublisher::default();
        assert_eq!(publisher.serve(None, false, 0), FrameServed::NoScreen);
        let empty = Screen { mode: None, ..screen(0) };
        assert_eq!(publisher.serve(Some(&empty), true, 0), FrameServed::NoScreen);
        assert_eq!(publisher.serve(Some(&screen(0)), true, 0), FrameServed::Waiting);
    }

    #[test]
    fn copies_row_by_row_when_the_resource_is_wider_than_the_mode() {
        let (mut publisher, memory) = publisher();
        let stride = 24_usize;
        let pixels: Vec<u8> = (0..stride * 2).map(|index| u8::try_from(index).unwrap()).collect();
        let wide = Screen { stride: u64::try_from(stride).unwrap(), pixels: pixels.clone(), ..screen(0) };
        publisher.serve(Some(&wide), true, 1);
        let mut expected = pixels[..16].to_vec();
        expected.extend_from_slice(&pixels[stride..stride + 16]);
        assert_eq!(memory.frame_in(2, FRAME_BYTES)[..FRAME_BYTES], expected[..]);
    }

    #[test]
    fn a_served_turn_without_enough_pixels_changes_nothing_in_the_buffer() {
        let (mut publisher, memory) = publisher();
        let short = Screen { pixels: vec![5; FRAME_BYTES - 1], ..screen(0) };
        assert_eq!(publisher.serve(Some(&short), true, 1), FrameServed::Served);
        assert_eq!((memory.front(), memory.is_fresh(), memory.sequence_of(2)), (1, false, 0));
    }
}
