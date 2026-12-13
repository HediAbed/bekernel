use std::cell::Cell;

use super::evdev::EvdevEvent;
use crate::FrameServed;

pub const CONTROL_BYTES: usize = 64;
pub const EVENT_CAPACITY: usize = 1 << 12;
pub const EVENT_WORDS: usize = 3;
const EVENT_WORD_BYTES: usize = size_of::<f64>();
pub const CONTROL_SIZE: usize = CONTROL_BYTES + EVENT_CAPACITY * EVENT_WORDS * EVENT_WORD_BYTES;
pub const EVENT_RING_OFFSET: usize = CONTROL_BYTES;
const IDLE_WAITING: i32 = 1;
const KICK_PENDING: i32 = 2;
const NOT_IDLE: i32 = 0;
const WANTED: i32 = 1;
const UNWANTED: i32 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Word {
    Bell,
    Idle,
    FrameWant,
    EventHead,
    EventTail,
}

impl Word {
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }
}

pub trait ControlMemory {
    fn load(&self, word: Word) -> i32;
    fn store(&self, word: Word, value: i32);
    fn add(&self, word: Word, amount: i32);
    fn compare_exchange(&self, word: Word, expected: i32, replacement: i32) -> i32;
    fn read_events(&self, first: usize, events: &mut [f64]);
    fn write_events(&self, first: usize, events: &[f64]);
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pump {
    pub kick: bool,
    pub retry: bool,
}

#[derive(Debug)]
pub struct ControlWriter<M> {
    memory: M,
    pending: Vec<f64>,
    head: i32,
    tail_seen: i32,
    retry_armed: bool,
    closed: bool,
}

fn slot_of(position: i32) -> usize {
    position.cast_unsigned() as usize & (EVENT_CAPACITY - 1)
}

impl<M: ControlMemory> ControlWriter<M> {
    pub const fn new(memory: M) -> Self {
        Self { memory, pending: Vec::new(), head: 0, tail_seen: 0, retry_armed: false, closed: false }
    }

    pub fn push(&mut self, event: EvdevEvent) -> Pump {
        if self.closed {
            return Pump::default();
        }
        self.pending.extend(event.words());
        self.pump()
    }

    pub fn retry_fired(&mut self) -> Pump {
        self.retry_armed = false;
        if self.closed { Pump::default() } else { self.pump() }
    }

    pub fn want_frame(&mut self) -> bool {
        if self.closed || self.memory.load(Word::FrameWant) != UNWANTED {
            return false;
        }
        self.memory.store(Word::FrameWant, WANTED);
        self.ring()
    }

    pub fn close(&mut self) {
        self.closed = true;
        self.pending.clear();
    }

    fn pump(&mut self) -> Pump {
        let kick = self.write_pending() && self.ring();
        let retry = !self.pending.is_empty() && !self.retry_armed;
        self.retry_armed |= retry;
        Pump { kick, retry }
    }

    fn free_slots(&mut self, wanted: usize) -> usize {
        let free =
            |head: i32, tail: i32| EVENT_CAPACITY - usize::try_from(head.wrapping_sub(tail)).unwrap_or(0);
        let known = free(self.head, self.tail_seen);
        if known >= wanted {
            return known;
        }
        self.tail_seen = self.memory.load(Word::EventTail);
        free(self.head, self.tail_seen)
    }

    fn write_pending(&mut self) -> bool {
        let count = self.free_slots(self.pending.len() / EVENT_WORDS).min(self.pending.len() / EVENT_WORDS);
        if count == 0 {
            return false;
        }
        let first = slot_of(self.head);
        let until_wrap = (EVENT_CAPACITY - first).min(count);
        self.memory.write_events(first, &self.pending[..until_wrap * EVENT_WORDS]);
        if until_wrap < count {
            self.memory.write_events(0, &self.pending[until_wrap * EVENT_WORDS..count * EVENT_WORDS]);
        }
        self.head = self.head.wrapping_add(i32::try_from(count).unwrap_or(0));
        self.memory.store(Word::EventHead, self.head);
        self.pending.drain(..count * EVENT_WORDS);
        true
    }

    fn ring(&self) -> bool {
        self.memory.add(Word::Bell, 1);
        self.memory.compare_exchange(Word::Idle, IDLE_WAITING, KICK_PENDING) == IDLE_WAITING
    }
}

#[derive(Debug)]
pub struct ControlReader<M> {
    memory: M,
    seen: Cell<i32>,
    want_pending: Cell<bool>,
}

impl<M: ControlMemory> ControlReader<M> {
    pub const fn new(memory: M) -> Self {
        Self { memory, seen: Cell::new(0), want_pending: Cell::new(false) }
    }

    pub fn attach(&self, idling: bool) {
        if idling {
            self.memory.store(Word::Idle, IDLE_WAITING);
        }
    }

    pub fn detach(&self) {
        self.memory.store(Word::Idle, NOT_IDLE);
    }

    #[must_use]
    pub fn needs_drain(&self) -> bool {
        self.memory.load(Word::Bell) != self.seen.get() || self.want_pending.get()
    }

    pub fn idle(&self) -> bool {
        self.memory.store(Word::Idle, IDLE_WAITING);
        if self.memory.load(Word::Bell) == self.seen.get() {
            return false;
        }
        self.memory.store(Word::Idle, NOT_IDLE);
        true
    }

    pub fn awake(&self) {
        self.memory.store(Word::Idle, NOT_IDLE);
    }

    pub fn kicked(&self, idling: bool) {
        if idling {
            self.memory.compare_exchange(Word::Idle, KICK_PENDING, IDLE_WAITING);
        }
    }

    pub fn begin_drain(&self) {
        self.seen.set(self.memory.load(Word::Bell));
    }

    pub fn drain_events(&self, mut apply: impl FnMut(EvdevEvent)) {
        let head = self.memory.load(Word::EventHead);
        let tail = self.memory.load(Word::EventTail);
        let count = usize::try_from(head.wrapping_sub(tail)).unwrap_or(0).min(EVENT_CAPACITY);
        if count == 0 {
            return;
        }
        let first = slot_of(tail);
        let until_wrap = (EVENT_CAPACITY - first).min(count);
        self.read_run(first, until_wrap, &mut apply);
        self.read_run(0, count - until_wrap, &mut apply);
        self.memory.store(Word::EventTail, tail.wrapping_add(i32::try_from(count).unwrap_or(0)));
    }

    fn read_run(&self, first: usize, count: usize, apply: &mut impl FnMut(EvdevEvent)) {
        if count == 0 {
            return;
        }
        let mut words = vec![0.0; count * EVENT_WORDS];
        self.memory.read_events(first, &mut words);
        for chunk in words.as_chunks::<EVENT_WORDS>().0 {
            if let Some(event) = EvdevEvent::from_words(*chunk) {
                apply(event);
            }
        }
    }

    pub fn serve_frames(&self, serve: impl FnOnce() -> FrameServed) {
        self.want_pending.set(false);
        if self.memory.load(Word::FrameWant) == UNWANTED {
            return;
        }
        match serve() {
            FrameServed::Served | FrameServed::NoScreen => self.memory.store(Word::FrameWant, UNWANTED),
            FrameServed::NotDue => self.want_pending.set(true),
            FrameServed::Waiting => {}
        }
    }
}

#[cfg(test)]
mod tests;
