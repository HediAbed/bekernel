use crate::{BadRingSize, Control, DATA_OFFSET, PAGE_BYTES};

pub const CONSOLE_RING_BYTES: usize = 1 << 18;

const RECORD_HEADER_BYTES: usize = 4;
const ALIGN_MASK: usize = 3;
const LOCK_SPINS: u32 = 100;
const LOCK_WAIT_MS: u32 = 1;
const LAZY_MS: f64 = 2.0;
const IDLE_WAIT_MS: f64 = 60_000.0;
const FALLBACK_EAGER_MS: f64 = 4.0;
const NOT_WAITING: i32 = 0;
const FREE: i32 = 0;
const HELD: i32 = 1;
const CLOSED: i32 = 1;

#[must_use]
pub fn console_ring_pages() -> u32 {
    u32::try_from((DATA_OFFSET + CONSOLE_RING_BYTES) as u64 / PAGE_BYTES).unwrap_or(u32::MAX)
}

pub const WAITING_EAGER: i32 = 1;
pub const WAITING_LAZY: i32 = 2;

pub trait ReaderWords {
    fn capacity(&self) -> usize;
    fn load(&self, word: Control) -> i32;
    fn store(&self, word: Control, value: i32);
    fn compare_exchange(&self, word: Control, expected: i32, replacement: i32) -> i32;
    fn notify(&self, word: Control);
    fn wait(&self, word: Control, expected: i32, timeout_ms: u32);
    fn record_length(&self, record_at: usize) -> i32;
    fn read(&self, at: usize, into: &mut [u8]);
    fn zero(&self, at: usize, length: usize);
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wait {
    pub mode: i32,
    pub timeout_ms: f64,
    pub fallback_ms: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Again,
    Wait(Wait),
}

#[derive(Debug)]
pub struct ConsoleReader<W: ReaderWords> {
    words: W,
    capacity: usize,
}

fn padded(length: usize) -> usize {
    (length + ALIGN_MASK) & !ALIGN_MASK
}

fn advance(position: i32, length: usize) -> i32 {
    position.wrapping_add(i32::try_from(RECORD_HEADER_BYTES + padded(length)).unwrap_or(i32::MAX))
}

fn length_of(word: i32) -> usize {
    usize::try_from(word).unwrap_or_default()
}

fn offset_of(position: i32) -> usize {
    position.cast_unsigned() as usize
}

impl<W: ReaderWords> ConsoleReader<W> {
    pub fn new(words: W) -> Result<Self, BadRingSize> {
        let capacity = words.capacity();
        if capacity == 0 || !capacity.is_power_of_two() {
            return Err(BadRingSize(capacity));
        }
        Ok(Self { words, capacity })
    }

    fn mask(&self) -> usize {
        self.capacity - 1
    }

    fn committed_at_tail(&self) -> bool {
        let tail = self.words.load(Control::Tail);
        tail != self.words.load(Control::Head) && self.words.record_length(offset_of(tail) & self.mask()) != 0
    }

    pub fn kick(&self) {
        let waiting = self.words.load(Control::Waiting);
        if waiting != NOT_WAITING
            && self.words.compare_exchange(Control::Waiting, waiting, NOT_WAITING) == waiting
        {
            self.words.notify(Control::Waiting);
        }
    }

    pub fn take(&self) -> Option<Vec<u8>> {
        let mut spin = 0;
        while self.words.compare_exchange(Control::Lock, FREE, HELD) != FREE {
            if spin > LOCK_SPINS {
                return None;
            }
            spin += 1;
            self.words.wait(Control::Lock, HELD, LOCK_WAIT_MS);
        }
        let batch = self.take_locked();
        self.words.store(Control::Lock, FREE);
        self.words.notify(Control::Lock);
        batch
    }

    fn take_locked(&self) -> Option<Vec<u8>> {
        let tail_start = self.words.load(Control::Tail);
        let head = self.words.load(Control::Head);
        let mut tail = tail_start;
        let mut total = 0;
        while tail != head {
            let length = length_of(self.words.record_length(offset_of(tail) & self.mask()));
            if length == 0 {
                break;
            }
            total += length;
            tail = advance(tail, length);
        }
        if tail == tail_start {
            return None;
        }
        let bytes = self.copy_records(tail_start, tail, total);
        self.release(tail_start, tail);
        Some(bytes)
    }

    fn copy_records(&self, from: i32, until: i32, total: usize) -> Vec<u8> {
        let mut out = vec![0; total];
        let (mut position, mut written) = (from, 0);
        while position != until {
            let length = length_of(self.words.record_length(offset_of(position) & self.mask()));
            let at = (offset_of(position) + RECORD_HEADER_BYTES) & self.mask();
            let first = length.min(self.capacity - at);
            self.words.read(at, &mut out[written..written + first]);
            if length > first {
                self.words.read(0, &mut out[written + first..written + length]);
            }
            written += length;
            position = advance(position, length);
        }
        out
    }

    fn release(&self, from: i32, until: i32) {
        let start = offset_of(from) & self.mask();
        let span = length_of(until.wrapping_sub(from));
        if start + span <= self.capacity {
            self.words.zero(start, span);
        } else {
            self.words.zero(start, self.capacity - start);
            self.words.zero(0, start + span - self.capacity);
        }
        self.words.store(Control::Tail, until);
        if self.words.load(Control::Space) > 0 {
            self.words.notify(Control::Tail);
        }
    }

    pub fn step(&self, delivered: bool) -> Step {
        let mode = if delivered { WAITING_LAZY } else { WAITING_EAGER };
        self.words.store(Control::Waiting, mode);
        if mode == WAITING_EAGER && self.committed_at_tail() {
            self.words.store(Control::Waiting, NOT_WAITING);
            return Step::Again;
        }
        let lazy = mode == WAITING_LAZY;
        let timeout_ms = if lazy { LAZY_MS } else { IDLE_WAIT_MS };
        let fallback_ms = if lazy { LAZY_MS } else { FALLBACK_EAGER_MS };
        Step::Wait(Wait { mode, timeout_ms, fallback_ms })
    }

    pub fn settled(&self, mode: i32) {
        self.words.compare_exchange(Control::Waiting, mode, NOT_WAITING);
    }

    pub fn close(&self) {
        self.words.store(Control::Closed, CLOSED);
        self.words.notify(Control::Tail);
        self.kick();
    }
}

#[cfg(test)]
mod tests;
