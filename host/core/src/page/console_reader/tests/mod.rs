use std::cell::{Cell, RefCell};

use super::*;

const CAPACITY: usize = 64;

#[derive(Debug)]
struct Ring {
    control: [Cell<i32>; 6],
    data: RefCell<Vec<u8>>,
    notified: RefCell<Vec<Control>>,
}

impl Ring {
    fn new() -> Self {
        Self {
            control: Default::default(),
            data: RefCell::new(vec![0; CAPACITY]),
            notified: RefCell::default(),
        }
    }

    fn put(&self, bytes: &[u8]) {
        let head = self.control[Control::Head.index()].get();
        let at = offset_of(head) & (CAPACITY - 1);
        let mut data = self.data.borrow_mut();
        let body = (at + RECORD_HEADER_BYTES) & (CAPACITY - 1);
        for (index, byte) in bytes.iter().enumerate() {
            data[(body + index) & (CAPACITY - 1)] = *byte;
        }
        data[at..at + RECORD_HEADER_BYTES]
            .copy_from_slice(&i32::try_from(bytes.len()).unwrap().to_le_bytes());
        self.control[Control::Head.index()].set(advance(head, bytes.len()));
    }

    fn word(&self, control: Control) -> i32 {
        self.control[control.index()].get()
    }
}

impl ReaderWords for &Ring {
    fn capacity(&self) -> usize {
        CAPACITY
    }

    fn load(&self, word: Control) -> i32 {
        self.word(word)
    }

    fn store(&self, word: Control, value: i32) {
        self.control[word.index()].set(value);
    }

    fn compare_exchange(&self, word: Control, expected: i32, replacement: i32) -> i32 {
        let was = self.word(word);
        if was == expected {
            self.store(word, replacement);
        }
        was
    }

    fn notify(&self, word: Control) {
        self.notified.borrow_mut().push(word);
    }

    fn wait(&self, _: Control, _: i32, _: u32) {}

    fn record_length(&self, record_at: usize) -> i32 {
        i32::from_le_bytes(self.data.borrow()[record_at..record_at + RECORD_HEADER_BYTES].try_into().unwrap())
    }

    fn read(&self, at: usize, into: &mut [u8]) {
        into.copy_from_slice(&self.data.borrow()[at..at + into.len()]);
    }

    fn zero(&self, at: usize, length: usize) {
        self.data.borrow_mut()[at..at + length].fill(0);
    }
}

#[test]
fn a_ring_of_a_size_that_is_not_a_power_of_two_is_refused() {
    #[derive(Debug)]
    struct Odd;
    impl ReaderWords for Odd {
        fn capacity(&self) -> usize {
            48
        }
        fn load(&self, _: Control) -> i32 {
            0
        }
        fn store(&self, _: Control, _: i32) {}
        fn compare_exchange(&self, _: Control, _: i32, _: i32) -> i32 {
            0
        }
        fn notify(&self, _: Control) {}
        fn wait(&self, _: Control, _: i32, _: u32) {}
        fn record_length(&self, _: usize) -> i32 {
            0
        }
        fn read(&self, _: usize, _: &mut [u8]) {}
        fn zero(&self, _: usize, _: usize) {}
    }
    assert_eq!(ConsoleReader::new(Odd).unwrap_err(), BadRingSize(48));
}

#[test]
fn committed_records_are_taken_together_in_order_and_the_ring_is_cleared() {
    let ring = Ring::new();
    let reader = ConsoleReader::new(&ring).unwrap();
    ring.put(b"hello ");
    ring.put(b"world");
    assert_eq!(reader.take(), Some(b"hello world".to_vec()));
    assert_eq!(reader.take(), None);
    assert!(ring.data.borrow().iter().all(|byte| *byte == 0));
    assert_eq!(ring.word(Control::Tail), ring.word(Control::Head));
}

#[test]
fn a_record_that_wraps_the_end_of_the_ring_is_read_in_one_piece() {
    let ring = Ring::new();
    let reader = ConsoleReader::new(&ring).unwrap();
    ring.put(&[7; 40]);
    assert_eq!(reader.take().unwrap().len(), 40);
    ring.put(b"abcdefghij");
    assert_eq!(reader.take(), Some(b"abcdefghij".to_vec()));
}

#[test]
fn a_record_whose_length_is_not_committed_yet_is_left_for_later() {
    let ring = Ring::new();
    let reader = ConsoleReader::new(&ring).unwrap();
    ring.put(b"one");
    ring.control[Control::Head.index()].set(advance(ring.word(Control::Head), 5));
    assert_eq!(reader.take(), Some(b"one".to_vec()));
    assert_eq!(reader.take(), None);
}

#[test]
fn a_writer_waiting_for_room_is_woken_by_the_take() {
    let ring = Ring::new();
    let reader = ConsoleReader::new(&ring).unwrap();
    ring.put(b"x");
    ring.control[Control::Space.index()].set(1);
    reader.take();
    assert_eq!(*ring.notified.borrow(), vec![Control::Tail, Control::Lock]);
}

#[test]
fn a_busy_lock_gives_up_after_the_spins() {
    let ring = Ring::new();
    let reader = ConsoleReader::new(&ring).unwrap();
    ring.control[Control::Lock.index()].set(HELD);
    ring.put(b"x");
    assert_eq!(reader.take(), None);
}

#[test]
fn after_data_the_reader_waits_briefly_and_after_none_it_waits_for_a_writer() {
    let ring = Ring::new();
    let reader = ConsoleReader::new(&ring).unwrap();
    assert_eq!(reader.step(true), Step::Wait(Wait { mode: WAITING_LAZY, timeout_ms: 2.0, fallback_ms: 2.0 }));
    assert_eq!(ring.word(Control::Waiting), WAITING_LAZY);
    assert_eq!(
        reader.step(false),
        Step::Wait(Wait { mode: WAITING_EAGER, timeout_ms: 60_000.0, fallback_ms: 4.0 })
    );
}

#[test]
fn a_record_that_arrived_while_going_idle_makes_the_reader_run_again_at_once() {
    let ring = Ring::new();
    let reader = ConsoleReader::new(&ring).unwrap();
    ring.put(b"late");
    assert_eq!(reader.step(false), Step::Again);
    assert_eq!(ring.word(Control::Waiting), 0);
}

#[test]
fn a_settled_wait_clears_the_waiting_flag_only_while_it_is_the_one_that_was_armed() {
    let ring = Ring::new();
    let reader = ConsoleReader::new(&ring).unwrap();
    ring.control[Control::Waiting.index()].set(WAITING_LAZY);
    reader.settled(WAITING_EAGER);
    assert_eq!(ring.word(Control::Waiting), WAITING_LAZY);
    reader.settled(WAITING_LAZY);
    assert_eq!(ring.word(Control::Waiting), 0);
}

#[test]
fn closing_marks_the_ring_and_wakes_the_writers() {
    let ring = Ring::new();
    let reader = ConsoleReader::new(&ring).unwrap();
    ring.control[Control::Waiting.index()].set(WAITING_EAGER);
    reader.close();
    assert_eq!(ring.word(Control::Closed), CLOSED);
    assert_eq!(*ring.notified.borrow(), vec![Control::Tail, Control::Waiting]);
}
