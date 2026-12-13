pub const DATA_OFFSET: usize = 65_536;
pub const WORD_BYTES: usize = 4;
const RECORD_HEADER_BYTES: usize = 4;
const ALIGN_MASK: usize = 3;
const MAX_RECORD_SHIFT: u32 = 2;
const LAZY_SHIFT: u32 = 3;
const WAIT_SLICE_MS: u32 = 100;
const WAITING_EAGER: i32 = 1;
const NOT_WAITING: i32 = 0;
const CLOSED: i32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Head,
    Tail,
    Waiting,
    Space,
    Closed,
    Lock,
}

impl Control {
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }
}

pub trait RingWords {
    fn capacity(&self) -> usize;
    fn load(&self, word: Control) -> i32;
    fn compare_exchange(&self, word: Control, expected: i32, replacement: i32) -> i32;
    fn add(&self, word: Control, amount: i32);
    fn notify(&self, word: Control);
    fn wait(&self, word: Control, expected: i32, timeout_ms: u32);
    fn store_length(&self, record_at: usize, length: i32);
    fn copy_record(&self, data_at: usize, source_at: usize, length: usize);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("console ring: bad size {0}")]
pub struct BadRingSize(pub usize);

#[derive(Debug)]
pub struct ConsoleWriter<W: RingWords> {
    words: W,
    capacity: usize,
    max_record: usize,
    lazy_bytes: usize,
}

fn padded(length: usize) -> usize {
    (length + ALIGN_MASK) & !ALIGN_MASK
}

fn wide(length: usize) -> i32 {
    i32::try_from(length).unwrap_or(i32::MAX)
}

impl<W: RingWords> ConsoleWriter<W> {
    pub fn new(words: W) -> Result<Self, BadRingSize> {
        let capacity = words.capacity();
        if capacity == 0 || !capacity.is_power_of_two() {
            return Err(BadRingSize(capacity));
        }
        Ok(Self {
            words,
            capacity,
            max_record: capacity >> MAX_RECORD_SHIFT,
            lazy_bytes: capacity >> LAZY_SHIFT,
        })
    }

    pub fn write(&self, pointer: usize, length: usize) {
        if self.words.load(Control::Closed) != NOT_WAITING {
            return;
        }
        let mut offset = 0;
        while offset < length {
            let count = (length - offset).min(self.max_record);
            let at = pointer + offset;
            if !self.try_write(at, count) && !self.wait_write(at, count) {
                return;
            }
            offset += count;
        }
    }

    fn reserve(&self, need: usize) -> Option<(i32, usize)> {
        let words = &self.words;
        let mut head = words.load(Control::Head);
        loop {
            let used = usize::try_from(head.wrapping_sub(words.load(Control::Tail))).unwrap_or(0) + need;
            if used > self.capacity {
                return None;
            }
            let was = words.compare_exchange(Control::Head, head, head.wrapping_add(wide(need)));
            if was == head {
                return Some((head, used));
            }
            head = was;
        }
    }

    fn try_write(&self, source_at: usize, length: usize) -> bool {
        let need = RECORD_HEADER_BYTES + padded(length);
        let Some((head, used)) = self.reserve(need) else {
            return false;
        };
        let mask = self.capacity - 1;
        let start = head.cast_unsigned() as usize;
        let at = (start + RECORD_HEADER_BYTES) & mask;
        let first = length.min(self.capacity - at);
        self.words.copy_record(at, source_at, first);
        if length > first {
            self.words.copy_record(0, source_at + first, length - first);
        }
        self.words.store_length(start & mask, wide(length));
        let waiting = self.words.load(Control::Waiting);
        if waiting != NOT_WAITING && (waiting == WAITING_EAGER || used >= self.lazy_bytes) {
            self.kick(waiting);
        }
        true
    }

    fn kick(&self, waiting: i32) {
        if waiting != NOT_WAITING
            && self.words.compare_exchange(Control::Waiting, waiting, NOT_WAITING) == waiting
        {
            self.words.notify(Control::Waiting);
        }
    }

    fn wait_write(&self, source_at: usize, length: usize) -> bool {
        self.words.add(Control::Space, 1);
        let written = self.wait_for_room(source_at, length);
        self.words.add(Control::Space, -1);
        written
    }

    fn wait_for_room(&self, source_at: usize, length: usize) -> bool {
        loop {
            if self.words.load(Control::Closed) == CLOSED {
                return false;
            }
            let tail = self.words.load(Control::Tail);
            if self.try_write(source_at, length) {
                return true;
            }
            self.kick(self.words.load(Control::Waiting));
            self.words.wait(Control::Tail, tail, WAIT_SLICE_MS);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    const RING_BYTES: usize = 64;

    #[derive(Debug)]
    struct Fake {
        control: [Cell<i32>; 5],
        data: RefCell<Vec<u8>>,
        lengths: RefCell<Vec<(usize, i32)>>,
        source: Vec<u8>,
        notified: Cell<u32>,
        waits: Cell<u32>,
        reader_frees_on_wait: Cell<usize>,
    }

    impl Fake {
        fn new(source: Vec<u8>) -> Self {
            Self {
                control: Default::default(),
                data: RefCell::new(vec![0; RING_BYTES]),
                lengths: RefCell::default(),
                source,
                notified: Cell::new(0),
                waits: Cell::new(0),
                reader_frees_on_wait: Cell::new(0),
            }
        }
    }

    impl RingWords for &Fake {
        fn capacity(&self) -> usize {
            RING_BYTES
        }

        fn load(&self, word: Control) -> i32 {
            self.control[word.index()].get()
        }

        fn compare_exchange(&self, word: Control, expected: i32, replacement: i32) -> i32 {
            let cell = &self.control[word.index()];
            let was = cell.get();
            if was == expected {
                cell.set(replacement);
            }
            was
        }

        fn add(&self, word: Control, amount: i32) {
            let cell = &self.control[word.index()];
            cell.set(cell.get() + amount);
        }

        fn notify(&self, _: Control) {
            self.notified.set(self.notified.get() + 1);
        }

        fn wait(&self, _: Control, _: i32, _: u32) {
            self.waits.set(self.waits.get() + 1);
            let freed = i32::try_from(self.reader_frees_on_wait.get()).unwrap();
            let tail = &self.control[Control::Tail.index()];
            tail.set(tail.get() + freed);
        }

        fn store_length(&self, record_at: usize, length: i32) {
            self.lengths.borrow_mut().push((record_at, length));
        }

        fn copy_record(&self, data_at: usize, source_at: usize, length: usize) {
            let mut data = self.data.borrow_mut();
            data[data_at..data_at + length].copy_from_slice(&self.source[source_at..source_at + length]);
        }
    }

    fn writer(fake: &Fake) -> ConsoleWriter<&Fake> {
        ConsoleWriter::new(fake).unwrap()
    }

    #[test]
    fn a_ring_whose_size_is_not_a_power_of_two_is_refused() {
        #[derive(Debug)]
        struct Odd;
        impl RingWords for Odd {
            fn capacity(&self) -> usize {
                RING_BYTES + 1
            }
            fn load(&self, _: Control) -> i32 {
                0
            }
            fn compare_exchange(&self, _: Control, _: i32, _: i32) -> i32 {
                0
            }
            fn add(&self, _: Control, _: i32) {}
            fn notify(&self, _: Control) {}
            fn wait(&self, _: Control, _: i32, _: u32) {}
            fn store_length(&self, _: usize, _: i32) {}
            fn copy_record(&self, _: usize, _: usize, _: usize) {}
        }
        assert_eq!(ConsoleWriter::new(Odd).unwrap_err(), BadRingSize(RING_BYTES + 1));
    }

    #[test]
    fn a_record_is_stored_after_its_header_and_its_length_is_published_last() {
        let fake = Fake::new(b"hello world".to_vec());
        writer(&fake).write(6, 5);
        assert_eq!(&fake.data.borrow()[4..9], b"world");
        assert_eq!(*fake.lengths.borrow(), [(0, 5)]);
        assert_eq!(fake.control[Control::Head.index()].get(), 12);
    }

    #[test]
    fn a_record_that_runs_past_the_end_wraps_to_the_start_of_the_data() {
        let fake = Fake::new(b"0123456789".to_vec());
        fake.control[Control::Head.index()].set(52);
        fake.control[Control::Tail.index()].set(52);
        writer(&fake).write(0, 10);
        let data = fake.data.borrow();
        assert_eq!(&data[56..64], b"01234567");
        assert_eq!(&data[0..2], b"89");
        assert_eq!(*fake.lengths.borrow(), [(52, 10)]);
    }

    #[test]
    fn a_waiting_reader_is_woken_once_when_it_waits_for_every_record() {
        let fake = Fake::new(b"abcd".to_vec());
        fake.control[Control::Waiting.index()].set(WAITING_EAGER);
        let ring = writer(&fake);
        ring.write(0, 4);
        ring.write(0, 4);
        assert_eq!(fake.notified.get(), 1);
        assert_eq!(fake.control[Control::Waiting.index()].get(), NOT_WAITING);
    }

    #[test]
    fn a_full_ring_makes_the_writer_wait_for_the_reader_and_then_write() {
        let fake = Fake::new(vec![7; RING_BYTES]);
        fake.control[Control::Head.index()].set(60);
        fake.reader_frees_on_wait.set(60);
        writer(&fake).write(0, 8);
        assert_eq!(fake.waits.get(), 1);
        assert_eq!(fake.control[Control::Space.index()].get(), 0);
        assert_eq!(fake.lengths.borrow().len(), 1);
    }

    #[test]
    fn a_closed_ring_takes_nothing_and_a_ring_closed_during_the_wait_ends_the_write() {
        let fake = Fake::new(vec![1; RING_BYTES]);
        fake.control[Control::Closed.index()].set(CLOSED);
        writer(&fake).write(0, 4);
        assert!(fake.lengths.borrow().is_empty());

        let full = Fake::new(vec![1; RING_BYTES]);
        full.control[Control::Head.index()].set(i32::try_from(RING_BYTES).unwrap());
        let ring = writer(&full);
        full.control[Control::Closed.index()].set(CLOSED);
        ring.wait_write(0, 4);
        assert!(full.lengths.borrow().is_empty());
        assert_eq!(full.control[Control::Space.index()].get(), 0);
    }

    #[test]
    fn a_long_write_is_cut_into_records_of_a_quarter_of_the_ring() {
        let fake = Fake::new(vec![5; RING_BYTES]);
        fake.reader_frees_on_wait.set(RING_BYTES);
        writer(&fake).write(0, 40);
        let lengths: Vec<i32> = fake.lengths.borrow().iter().map(|(_, length)| *length).collect();
        assert_eq!(lengths, [16, 16, 8]);
    }
}
