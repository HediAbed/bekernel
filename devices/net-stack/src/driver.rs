use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use device_kit::errno::{EFAULT, EINVAL};
use device_kit::{GuestFault, Host};

use crate::env::{Env, Runtime};
use crate::flow::{Flow, Stop};
use crate::proto::ETH_HEADER;
use crate::stack::Stack;

const MIB: usize = 1024 * 1024;
const MAX_IP_PACKET: usize = 0xffff;
pub const RX_LIMIT_BYTES: usize = 32 * MIB;
pub const MAX_TX_FRAME: usize = ETH_HEADER + MAX_IP_PACKET;
pub const MALFORMED_FRAME_LOG: &str =
    "[net] dropped malformed frame: RangeError: Offset is outside the bounds of the DataView";

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("{0} is not a valid length for the guest driver")]
    Length(i64),
    #[error(transparent)]
    Fault(#[from] GuestFault),
}

impl Refused {
    #[must_use]
    pub fn errno(self) -> i64 {
        match self {
            Self::Length(_) => -EINVAL,
            Self::Fault(_) => -EFAULT,
        }
    }
}

#[derive(Debug, Default)]
struct Ring {
    frames: VecDeque<Vec<u8>>,
    bytes: usize,
}

impl Ring {
    fn push(&mut self, frame: Vec<u8>) -> bool {
        let total = self.bytes.saturating_add(frame.len());
        if total > RX_LIMIT_BYTES {
            return false;
        }
        self.bytes = total;
        self.frames.push_back(frame);
        true
    }

    fn pop(&mut self) -> Option<Vec<u8>> {
        let frame = self.frames.pop_front()?;
        self.bytes -= frame.len();
        Some(frame)
    }

    fn head_length(&self) -> usize {
        self.frames.front().map_or(0, Vec::len)
    }

    fn clear(&mut self) {
        self.frames.clear();
        self.bytes = 0;
    }
}

fn length_as_i64(length: usize) -> i64 {
    i64::try_from(length).unwrap_or(i64::MAX)
}

fn clamped(count: u64) -> usize {
    usize::try_from(count).unwrap_or(usize::MAX)
}

#[derive(Debug, Default)]
pub struct Driver {
    rx: RefCell<Ring>,
    linked: Cell<bool>,
    frame: RefCell<Vec<u8>>,
    dropped: Cell<u64>,
    unreported: Cell<bool>,
}

impl Driver {
    pub fn init(&self, host: &mut impl Host, address: u64, mac: &[u8]) -> i64 {
        match host.write_guest(address, mac) {
            Ok(()) => 0,
            Err(_) => -EFAULT,
        }
    }

    pub fn set_linked(&self, linked: bool) {
        self.linked.set(linked);
    }

    pub fn clear(&self) {
        self.rx.borrow_mut().clear();
        self.linked.set(false);
        self.frame.take();
        self.dropped.set(0);
        self.unreported.set(false);
    }

    pub fn dropped(&self) -> u64 {
        self.dropped.get()
    }

    pub fn take_drop_report(&self) -> bool {
        self.unreported.replace(false)
    }

    pub fn pending(&self) -> usize {
        self.rx.borrow().frames.len()
    }

    pub fn rx_len(&self) -> i64 {
        length_as_i64(self.rx.borrow().head_length())
    }

    pub fn enqueue(&self, host: &mut impl Host, frame: Vec<u8>) {
        if self.rx.borrow_mut().push(frame) {
            host.raise();
        } else {
            self.count_drop();
        }
    }

    fn count_drop(&self) {
        if self.dropped.get() == 0 {
            self.unreported.set(true);
        }
        self.dropped.set(self.dropped.get().saturating_add(1));
    }

    pub fn divert(&self, host: &mut impl Host, frame: Vec<u8>) -> Option<Vec<u8>> {
        if !self.linked.get() {
            return Some(frame);
        }
        self.enqueue(host, frame);
        None
    }

    pub fn recv(&self, host: &mut impl Host, address: u64, max: i64) -> i64 {
        let Some(frame) = self.rx.borrow_mut().pop() else {
            return 0;
        };
        if address == 0 {
            return length_as_i64(frame.len());
        }
        match Self::copy_out(host, address, max, &frame) {
            Ok(()) => length_as_i64(frame.len()),
            Err(refused) => refused.errno(),
        }
    }

    fn copy_out(host: &mut impl Host, address: u64, max: i64, frame: &[u8]) -> Result<(), Refused> {
        let room = u64::try_from(max).map_err(|_| Refused::Length(max))?;
        let count = clamped(room).min(frame.len());
        host.write_guest(address, &frame[..count])?;
        Ok(())
    }

    pub fn read_frame(&self, host: &mut impl Host, address: u64, length: i64) -> Result<usize, Refused> {
        let count = usize::try_from(length)
            .ok()
            .filter(|count| *count <= MAX_TX_FRAME)
            .ok_or(Refused::Length(length))?;
        let mut frame = self.frame.borrow_mut();
        frame.clear();
        frame.resize(count, 0);
        host.read_guest(address, &mut frame)?;
        Ok(count)
    }

    pub fn frame_address(&self) -> *const u8 {
        self.frame.borrow().as_ptr()
    }

    pub fn accept(&self, host: &mut impl Host, address: u64, length: i64) -> Result<Vec<u8>, Refused> {
        self.read_frame(host, address, length)?;
        Ok(std::mem::take(&mut *self.frame.borrow_mut()))
    }

    pub fn process(&self, stack: &Stack, env: &mut impl Env, frame: Vec<u8>) {
        let outcome = stack.send(env, &frame);
        report(env, outcome);
        *self.frame.borrow_mut() = frame;
    }
}

pub fn report(env: &mut impl Runtime, outcome: Flow) {
    if let Err(Stop::Malformed(_)) = outcome {
        let _ = env.log(MALFORMED_FRAME_LOG);
    }
}

#[cfg(test)]
mod tests {
    use device_kit::fake::FakeHost;

    use super::*;

    const MEMORY_BYTES: usize = 4096;
    const MAC_AT: u64 = 16;
    const FRAME_AT: u64 = 256;
    const MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];

    fn host() -> FakeHost {
        FakeHost::with_memory(MEMORY_BYTES)
    }

    fn frame_of(length: usize, fill: u8) -> Vec<u8> {
        vec![fill; length]
    }

    #[test]
    fn init_writes_the_mac_to_the_guest() {
        let (driver, mut host) = (Driver::default(), host());
        assert_eq!(driver.init(&mut host, MAC_AT, &MAC), 0);
        assert_eq!(&host.memory[16..22], &MAC);
    }

    #[test]
    fn init_at_a_bad_address_faults_and_touches_nothing() {
        let (driver, mut host) = (Driver::default(), host());
        for address in [MEMORY_BYTES as u64 - 5, u64::MAX, 1 << 63] {
            assert_eq!(driver.init(&mut host, address, &MAC), -EFAULT);
        }
        assert_eq!(host.memory, vec![0; MEMORY_BYTES]);
    }

    #[test]
    fn a_short_mac_is_written_as_given() {
        let (driver, mut host) = (Driver::default(), host());
        assert_eq!(driver.init(&mut host, MEMORY_BYTES as u64, &[]), 0);
        assert_eq!(driver.init(&mut host, MAC_AT, &[7, 8, 9, 10]), 0);
        assert_eq!(&host.memory[16..21], &[7, 8, 9, 10, 0]);
    }

    #[test]
    fn frames_come_out_in_arrival_order_and_each_raises_once() {
        let (driver, mut host) = (Driver::default(), host());
        for fill in 1..=3 {
            driver.enqueue(&mut host, frame_of(usize::from(fill) * 10, fill));
        }
        assert_eq!((host.raised, driver.pending(), driver.rx_len()), (3, 3, 10));
        assert_eq!(driver.recv(&mut host, FRAME_AT, 100), 10);
        assert_eq!(&host.memory[256..266], &[1; 10]);
        assert_eq!(driver.rx_len(), 20);
        assert_eq!(driver.recv(&mut host, FRAME_AT, 100), 20);
        assert_eq!(driver.recv(&mut host, FRAME_AT, 100), 30);
        assert_eq!((driver.recv(&mut host, FRAME_AT, 100), driver.rx_len(), driver.pending()), (0, 0, 0));
    }

    #[test]
    fn recv_truncates_to_max_and_answers_the_whole_length() {
        let (driver, mut host) = (Driver::default(), host());
        driver.enqueue(&mut host, vec![9; 8]);
        assert_eq!(driver.recv(&mut host, FRAME_AT, 3), 8);
        assert_eq!(&host.memory[256..260], &[9, 9, 9, 0]);
    }

    #[test]
    fn recv_with_a_null_buffer_drops_the_head_without_touching_memory() {
        let (driver, mut host) = (Driver::default(), host());
        driver.enqueue(&mut host, vec![9; 8]);
        driver.enqueue(&mut host, vec![5; 4]);
        assert_eq!(driver.recv(&mut host, 0, 0), 8);
        assert_eq!(host.memory, vec![0; MEMORY_BYTES]);
        assert_eq!(driver.rx_len(), 4);
    }

    #[test]
    fn recv_with_zero_max_copies_nothing_but_consumes_the_frame() {
        let (driver, mut host) = (Driver::default(), host());
        driver.enqueue(&mut host, vec![9; 8]);
        assert_eq!(driver.recv(&mut host, FRAME_AT, 0), 8);
        assert_eq!(host.memory, vec![0; MEMORY_BYTES]);
        assert_eq!(driver.pending(), 0);
    }

    #[test]
    fn recv_at_a_bad_address_or_with_a_negative_max_consumes_the_frame_and_answers_an_errno() {
        let (driver, mut host) = (Driver::default(), host());
        driver.enqueue(&mut host, vec![9; 8]);
        driver.enqueue(&mut host, vec![9; 8]);
        driver.enqueue(&mut host, vec![9; 8]);
        assert_eq!(driver.recv(&mut host, MEMORY_BYTES as u64 - 4, 8), -EFAULT);
        assert_eq!(driver.recv(&mut host, FRAME_AT, -1), -EINVAL);
        assert_eq!(driver.recv(&mut host, u64::MAX, 8), -EFAULT);
        assert_eq!((driver.pending(), host.memory == vec![0; MEMORY_BYTES]), (0, true));
    }

    #[test]
    fn recv_accepts_a_max_beyond_the_frame_and_beyond_a_machine_word() {
        let (driver, mut host) = (Driver::default(), host());
        driver.enqueue(&mut host, vec![9; 8]);
        driver.enqueue(&mut host, vec![9; 8]);
        assert_eq!(driver.recv(&mut host, FRAME_AT, i64::MAX), 8);
        assert_eq!(driver.recv(&mut host, FRAME_AT, 1 << 40), 8);
    }

    #[test]
    fn an_empty_frame_is_queued_and_consumed_like_any_other() {
        let (driver, mut host) = (Driver::default(), host());
        driver.enqueue(&mut host, vec![]);
        assert_eq!((driver.pending(), driver.rx_len(), host.raised), (1, 0, 1));
        assert_eq!(driver.recv(&mut host, FRAME_AT, 4), 0);
        assert_eq!(driver.pending(), 0);
    }

    #[test]
    fn a_full_queue_drops_the_newest_frame_without_raising_and_recovers_after_a_pop() {
        let (driver, mut host) = (Driver::default(), host());
        let frame = MAX_TX_FRAME;
        let fits = RX_LIMIT_BYTES / frame;
        for _ in 0..fits {
            driver.enqueue(&mut host, frame_of(frame, 1));
        }
        let remainder = RX_LIMIT_BYTES - fits * frame;
        driver.enqueue(&mut host, frame_of(remainder + 1, 2));
        assert_eq!((driver.pending(), host.raised), (fits, fits));
        driver.enqueue(&mut host, frame_of(remainder, 3));
        assert_eq!((driver.pending(), host.raised), (fits + 1, fits + 1));
        assert_eq!(driver.recv(&mut host, 0, 0), i64::try_from(frame).unwrap());
        driver.enqueue(&mut host, frame_of(frame, 4));
        assert_eq!(driver.pending(), fits + 1);
    }

    #[test]
    fn a_frame_larger_than_the_whole_queue_is_never_kept() {
        let (driver, mut host) = (Driver::default(), host());
        driver.enqueue(&mut host, frame_of(RX_LIMIT_BYTES + 1, 1));
        assert_eq!((driver.pending(), host.raised), (0, 0));
    }

    #[test]
    fn clear_forgets_every_frame_the_link_the_counters_and_the_buffer() {
        let (driver, mut host) = (Driver::default(), host());
        driver.set_linked(true);
        driver.enqueue(&mut host, frame_of(RX_LIMIT_BYTES, 1));
        driver.enqueue(&mut host, vec![1]);
        host.memory[256] = 7;
        driver.read_frame(&mut host, FRAME_AT, 1).unwrap();
        driver.clear();
        assert_eq!((driver.pending(), driver.dropped(), driver.take_drop_report()), (0, 0, false));
        assert_eq!(driver.divert(&mut host, vec![2]), Some(vec![2]));
        assert_eq!(kept_frame(&driver), Vec::<u8>::new());
        driver.enqueue(&mut host, frame_of(RX_LIMIT_BYTES, 2));
        assert_eq!(driver.pending(), 1);
    }

    #[test]
    fn every_dropped_frame_is_counted_and_only_the_first_asks_for_a_report() {
        let (driver, mut host) = (Driver::default(), host());
        driver.enqueue(&mut host, frame_of(RX_LIMIT_BYTES, 1));
        assert_eq!((driver.dropped(), driver.take_drop_report()), (0, false));
        driver.enqueue(&mut host, vec![1]);
        driver.enqueue(&mut host, vec![1]);
        assert_eq!((driver.dropped(), driver.take_drop_report()), (2, true));
        driver.enqueue(&mut host, vec![1]);
        assert_eq!((driver.dropped(), driver.take_drop_report()), (3, false));
        assert_eq!((driver.pending(), host.raised), (1, 1));
    }

    #[test]
    fn a_dropped_frame_taken_by_divert_is_counted_too() {
        let (driver, mut host) = (Driver::default(), host());
        driver.set_linked(true);
        driver.enqueue(&mut host, frame_of(RX_LIMIT_BYTES, 1));
        assert_eq!(driver.divert(&mut host, vec![1]), None);
        assert_eq!(driver.dropped(), 1);
    }

    #[test]
    fn an_unlinked_driver_hands_the_frame_back_and_a_linked_one_queues_it() {
        let (driver, mut host) = (Driver::default(), host());
        assert_eq!(driver.divert(&mut host, vec![1, 2]), Some(vec![1, 2]));
        assert_eq!((driver.pending(), host.raised), (0, 0));
        driver.set_linked(true);
        assert_eq!(driver.divert(&mut host, vec![1, 2]), None);
        assert_eq!((driver.pending(), host.raised), (1, 1));
    }

    #[test]
    fn read_frame_copies_the_guest_bytes_once_and_exposes_them() {
        let (driver, mut host) = (Driver::default(), host());
        host.memory[256..260].copy_from_slice(&[1, 2, 3, 4]);
        assert_eq!(driver.read_frame(&mut host, FRAME_AT, 4), Ok(4));
        assert_eq!(kept_frame(&driver), vec![1, 2, 3, 4]);
        assert_eq!(driver.read_frame(&mut host, FRAME_AT, 0), Ok(0));
    }

    fn kept_frame(driver: &Driver) -> Vec<u8> {
        driver.frame.borrow().clone()
    }

    #[test]
    fn read_frame_refuses_bad_lengths_and_addresses_without_touching_anything() {
        let (driver, mut host) = (Driver::default(), host());
        let past = MEMORY_BYTES as u64;
        assert_eq!(driver.read_frame(&mut host, FRAME_AT, -1), Err(Refused::Length(-1)));
        let too_long = i64::try_from(MAX_TX_FRAME).unwrap() + 1;
        assert_eq!(driver.read_frame(&mut host, FRAME_AT, too_long), Err(Refused::Length(too_long)));
        assert_eq!(driver.read_frame(&mut host, FRAME_AT, i64::MIN), Err(Refused::Length(i64::MIN)));
        assert_eq!(
            driver.read_frame(&mut host, past - 3, 4),
            Err(Refused::Fault(GuestFault { address: past - 3, length: 4 }))
        );
        assert!(matches!(driver.read_frame(&mut host, u64::MAX, 1), Err(Refused::Fault(_))));
        assert_eq!(Refused::Length(0).errno(), -EINVAL);
    }

    #[test]
    fn accept_hands_over_the_frame_and_leaves_the_driver_buffer_empty() {
        let (driver, mut host) = (Driver::default(), host());
        host.memory[256..258].copy_from_slice(&[7, 8]);
        let frame = driver.accept(&mut host, FRAME_AT, 2).unwrap();
        assert_eq!(frame, vec![7, 8]);
        assert_eq!(kept_frame(&driver), Vec::<u8>::new());
    }
}
