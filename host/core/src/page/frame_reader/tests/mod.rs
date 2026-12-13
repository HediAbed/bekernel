use std::cell::RefCell;
use std::rc::Rc;

use super::*;

const WIDTH: u32 = 2;
const HEIGHT: u32 = 1;
const FRAME_BYTES: usize = 8;

#[derive(Debug)]
struct Shared {
    header: RefCell<[i32; FRAME_HEADER_WORDS]>,
    pixels: RefCell<Vec<u8>>,
}

#[derive(Debug, Clone)]
struct Memory(Rc<Shared>);

impl Memory {
    fn published(slot: usize, sequence: i32, fill: u8) -> Self {
        let mut header = [0; FRAME_HEADER_WORDS];
        header[FRAME_STATE_WORD] = i32::try_from(slot).unwrap() | FRAME_FRESH;
        for each in 0..3 {
            header[slot_word(each, FRAME_WIDTH_WORD)] = i32::try_from(WIDTH).unwrap();
            header[slot_word(each, FRAME_HEIGHT_WORD)] = i32::try_from(HEIGHT).unwrap();
        }
        header[slot_word(slot, FRAME_SEQUENCE_WORD)] = sequence;
        let mut pixels = vec![0; FRAME_DATA_BYTES + 3 * FRAME_BYTES];
        pixels[FRAME_DATA_BYTES + slot * FRAME_BYTES..][..FRAME_BYTES].fill(fill);
        Self(Rc::new(Shared { header: RefCell::new(header), pixels: RefCell::new(pixels) }))
    }

    fn state(&self) -> i32 {
        self.0.header.borrow()[FRAME_STATE_WORD]
    }
}

impl FrameSource for Memory {
    fn read_header(&self, header: &mut [i32; FRAME_HEADER_WORDS]) {
        *header = *self.0.header.borrow();
    }

    fn exchange_state(&self, value: i32) -> i32 {
        std::mem::replace(&mut self.0.header.borrow_mut()[FRAME_STATE_WORD], value)
    }

    fn read_pixels(&self, offset: usize, into: &mut [u8]) {
        into.copy_from_slice(&self.0.pixels.borrow()[offset..offset + into.len()]);
    }
}

fn reader_over(memory: &Memory) -> FrameReader<Memory> {
    let mut reader = FrameReader::default();
    reader.adopt(memory.clone(), FRAME_BYTES);
    reader
}

#[test]
fn a_reader_without_a_buffer_sees_nothing() {
    let reader: FrameReader<Memory> = FrameReader::default();
    assert!(!reader.is_ready());
    assert_eq!(reader.shape(), None);
    assert_eq!(reader.sequence(), 0);
}

#[test]
fn taking_a_fresh_frame_hands_the_old_front_slot_back_to_the_machine() {
    let memory = Memory::published(2, 7, 9);
    let mut reader = reader_over(&memory);
    reader.acquire();
    assert_eq!(memory.state(), 0);
    assert_eq!(reader.shape(), Some(FrameShape { width: WIDTH, height: HEIGHT, sequence: 7 }));
}

#[test]
fn a_frame_that_is_not_fresh_is_left_where_it_is() {
    let memory = Memory::published(2, 7, 9);
    memory.0.header.borrow_mut()[FRAME_STATE_WORD] = 2;
    let mut reader = reader_over(&memory);
    reader.acquire();
    assert_eq!(memory.state(), 2);
}

#[test]
fn the_pixels_come_from_the_front_slot() {
    let memory = Memory::published(2, 1, 9);
    let mut reader = reader_over(&memory);
    reader.acquire();
    let shape = reader.shape().unwrap();
    let mut into = vec![0; FRAME_BYTES];
    assert!(reader.read(shape, &mut into));
    assert_eq!(into, vec![9; FRAME_BYTES]);
}

#[test]
fn a_frame_larger_than_the_buffer_or_the_target_is_refused() {
    let memory = Memory::published(2, 1, 9);
    let mut reader = reader_over(&memory);
    reader.acquire();
    let shape = reader.shape().unwrap();
    assert!(!reader.read(shape, &mut [0; FRAME_BYTES - 1]));
    assert!(!reader.read(FrameShape { width: 3, ..shape }, &mut [0; FRAME_BYTES * 2]));
    assert!(!reader.read(FrameShape { width: 0, ..shape }, &mut [0; FRAME_BYTES]));
}

#[test]
fn adopting_a_new_buffer_starts_again_at_the_first_slot() {
    let first = Memory::published(2, 4, 1);
    let mut reader = reader_over(&first);
    reader.acquire();
    reader.adopt(Memory::published(0, 1, 2).clone(), FRAME_BYTES);
    assert_eq!(reader.shape().unwrap().sequence, 0);
}
