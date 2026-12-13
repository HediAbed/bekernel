use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::*;
use crate::page::evdev::{EvdevEvent, EvdevOp};

#[derive(Debug, Default)]
struct Shared {
    words: [Cell<i32>; 5],
    events: RefCell<Vec<f64>>,
}

#[derive(Debug, Clone)]
struct Memory(Rc<Shared>);

impl Memory {
    fn new() -> Self {
        let shared = Shared::default();
        *shared.events.borrow_mut() = vec![0.0; EVENT_CAPACITY * EVENT_WORDS];
        Self(Rc::new(shared))
    }

    fn word(&self, word: Word) -> i32 {
        self.0.words[word.index()].get()
    }
}

impl ControlMemory for Memory {
    fn load(&self, word: Word) -> i32 {
        self.word(word)
    }

    fn store(&self, word: Word, value: i32) {
        self.0.words[word.index()].set(value);
    }

    fn add(&self, word: Word, amount: i32) {
        self.store(word, self.word(word).wrapping_add(amount));
    }

    fn compare_exchange(&self, word: Word, expected: i32, replacement: i32) -> i32 {
        let was = self.word(word);
        if was == expected {
            self.store(word, replacement);
        }
        was
    }

    fn read_events(&self, first: usize, events: &mut [f64]) {
        let start = first * EVENT_WORDS;
        events.copy_from_slice(&self.0.events.borrow()[start..start + events.len()]);
    }

    fn write_events(&self, first: usize, events: &[f64]) {
        let start = first * EVENT_WORDS;
        self.0.events.borrow_mut()[start..start + events.len()].copy_from_slice(events);
    }
}

fn key(code: f64) -> EvdevEvent {
    EvdevEvent { op: EvdevOp::Key, first: code, second: 1.0 }
}

fn drained(reader: &ControlReader<Memory>) -> Vec<EvdevEvent> {
    let mut events = Vec::new();
    reader.drain_events(|event| events.push(event));
    events
}

#[test]
fn an_event_written_by_the_page_is_read_once_by_the_machine() {
    let memory = Memory::new();
    let mut writer = ControlWriter::new(memory.clone());
    let reader = ControlReader::new(memory.clone());
    writer.push(key(30.0));
    writer.push(key(31.0));
    assert_eq!(drained(&reader), vec![key(30.0), key(31.0)]);
    assert_eq!(drained(&reader), Vec::new());
    assert_eq!((memory.word(Word::EventHead), memory.word(Word::EventTail)), (2, 2));
}

#[test]
fn every_push_rings_the_bell_and_a_kick_is_asked_for_only_from_an_idle_machine() {
    let memory = Memory::new();
    let mut writer = ControlWriter::new(memory.clone());
    assert!(!writer.push(key(1.0)).kick);
    memory.store(Word::Idle, IDLE_WAITING);
    assert!(writer.push(key(2.0)).kick);
    assert_eq!(memory.word(Word::Idle), KICK_PENDING);
    assert!(!writer.push(key(3.0)).kick);
    assert_eq!(memory.word(Word::Bell), 3);
}

#[test]
fn a_full_ring_keeps_the_rest_pending_and_asks_for_one_retry() {
    let memory = Memory::new();
    let mut writer = ControlWriter::new(memory.clone());
    let mut last = Pump::default();
    for index in 0..=EVENT_CAPACITY {
        last = writer.push(key(1.0 + f64::from(u16::try_from(index % 100).unwrap())));
    }
    assert!(last.retry);
    assert!(!writer.push(key(7.0)).retry);
    let reader = ControlReader::new(memory.clone());
    assert_eq!(drained(&reader).len(), EVENT_CAPACITY);
    let again = writer.retry_fired();
    assert!(again.kick || !again.retry);
    assert_eq!(drained(&reader).len(), 2);
}

#[test]
fn events_wrap_around_the_end_of_the_ring_in_order() {
    let memory = Memory::new();
    let mut writer = ControlWriter::new(memory.clone());
    let reader = ControlReader::new(memory.clone());
    let filler = EVENT_CAPACITY - 2;
    for _ in 0..filler {
        writer.push(key(9.0));
    }
    assert_eq!(drained(&reader).len(), filler);
    for code in [1.0, 2.0, 3.0, 4.0] {
        writer.push(key(code));
    }
    assert_eq!(drained(&reader), vec![key(1.0), key(2.0), key(3.0), key(4.0)]);
}

#[test]
fn a_closed_writer_drops_events_and_asks_for_nothing() {
    let memory = Memory::new();
    let mut writer = ControlWriter::new(memory.clone());
    writer.close();
    assert_eq!(writer.push(key(1.0)), Pump::default());
    assert!(!writer.want_frame());
    assert_eq!(memory.word(Word::Bell), 0);
}

#[test]
fn asking_for_a_frame_twice_rings_once_until_the_machine_answered() {
    let memory = Memory::new();
    let mut writer = ControlWriter::new(memory.clone());
    writer.want_frame();
    writer.want_frame();
    assert_eq!(memory.word(Word::Bell), 1);
    assert_eq!(memory.word(Word::FrameWant), WANTED);
}

#[test]
fn the_machine_polls_the_bell_and_drains_when_it_changed() {
    let memory = Memory::new();
    let mut writer = ControlWriter::new(memory.clone());
    let reader = ControlReader::new(memory.clone());
    assert!(!reader.needs_drain());
    writer.push(key(1.0));
    assert!(reader.needs_drain());
    reader.begin_drain();
    assert!(!reader.needs_drain());
}

#[test]
fn going_idle_with_nothing_new_stays_idle_and_with_a_ring_stays_awake() {
    let memory = Memory::new();
    let mut writer = ControlWriter::new(memory.clone());
    let reader = ControlReader::new(memory.clone());
    assert!(!reader.idle());
    assert_eq!(memory.word(Word::Idle), IDLE_WAITING);
    writer.push(key(1.0));
    assert!(reader.idle());
    assert_eq!(memory.word(Word::Idle), NOT_IDLE);
}

#[test]
fn a_kick_the_machine_has_seen_makes_it_waiting_again() {
    let memory = Memory::new();
    let reader = ControlReader::new(memory.clone());
    memory.store(Word::Idle, KICK_PENDING);
    reader.kicked(false);
    assert_eq!(memory.word(Word::Idle), KICK_PENDING);
    reader.kicked(true);
    assert_eq!(memory.word(Word::Idle), IDLE_WAITING);
    reader.awake();
    assert_eq!(memory.word(Word::Idle), NOT_IDLE);
    reader.attach(true);
    assert_eq!(memory.word(Word::Idle), IDLE_WAITING);
    reader.detach();
    assert_eq!(memory.word(Word::Idle), NOT_IDLE);
}

#[test]
fn a_served_frame_clears_the_want_and_a_frame_not_due_stays_wanted_and_pending() {
    let memory = Memory::new();
    let mut writer = ControlWriter::new(memory.clone());
    let reader = ControlReader::new(memory.clone());
    writer.want_frame();
    reader.begin_drain();
    reader.serve_frames(|| FrameServed::NotDue);
    assert_eq!(memory.word(Word::FrameWant), WANTED);
    assert!(reader.needs_drain());
    reader.serve_frames(|| FrameServed::Served);
    assert_eq!(memory.word(Word::FrameWant), UNWANTED);
    assert!(!reader.needs_drain());
}

#[test]
fn a_screenless_machine_drops_the_want() {
    let memory = Memory::new();
    let mut writer = ControlWriter::new(memory.clone());
    let reader = ControlReader::new(memory.clone());
    writer.want_frame();
    reader.serve_frames(|| FrameServed::NoScreen);
    assert_eq!(memory.word(Word::FrameWant), UNWANTED);
}

#[test]
fn a_machine_that_waits_for_its_buffer_keeps_the_want() {
    let memory = Memory::new();
    let mut writer = ControlWriter::new(memory.clone());
    let reader = ControlReader::new(memory.clone());
    writer.want_frame();
    reader.serve_frames(|| FrameServed::Waiting);
    assert_eq!(memory.word(Word::FrameWant), WANTED);
}

#[test]
fn nothing_is_served_when_nothing_is_wanted() {
    let memory = Memory::new();
    let reader = ControlReader::new(memory);
    reader.serve_frames(|| panic!("served without a want"));
}
