use std::collections::VecDeque;

use device_kit::{GuestFault, Host};

use crate::error::SendError;
use crate::stats::Stats;
use device_kit::number::exact_u32;

pub const HEADER_BYTES: usize = 44;
pub const MAX_PAYLOAD_BYTES: usize = 64 * 1024;
const NO_BUFFER: u64 = 0;

#[derive(Debug, Clone, Default)]
pub struct VsockDevice {
    enabled: bool,
    probed: bool,
    closed: bool,
    guest_cid: u32,
    rx_max: u32,
    queue: VecDeque<Vec<u8>>,
    stats: Stats,
}

impl VsockDevice {
    #[must_use]
    pub fn new(enabled: bool) -> Self {
        Self { enabled, ..Self::default() }
    }

    #[must_use]
    pub fn probed(&self) -> bool {
        self.probed
    }

    #[must_use]
    pub fn guest_cid(&self) -> u32 {
        self.guest_cid
    }

    #[must_use]
    pub fn rx_max(&self) -> u32 {
        self.rx_max
    }

    #[must_use]
    pub fn queued(&self) -> usize {
        self.queue.len()
    }

    #[must_use]
    pub fn stats(&self) -> Stats {
        self.stats
    }

    pub fn init(&mut self, guest_cid: u32, rx_max: u32) -> bool {
        self.probed = true;
        if self.enabled {
            self.restore(guest_cid, rx_max);
        }
        self.enabled
    }

    pub fn restore(&mut self, guest_cid: u32, rx_max: u32) {
        self.probed = true;
        self.guest_cid = guest_cid;
        self.rx_max = rx_max;
    }

    pub fn restore_saved(&mut self, guest_cid: f64, rx_max: f64) -> bool {
        let (Some(guest_cid), Some(rx_max)) = (exact_u32(guest_cid), exact_u32(rx_max)) else {
            return false;
        };
        self.restore(guest_cid, rx_max);
        true
    }

    pub fn deliver(&mut self, host: &mut impl Host, packet: Vec<u8>) {
        if self.enabled && !self.closed {
            self.queue.push_back(packet);
            host.raise();
        }
    }

    pub fn refuse(&mut self) {
        self.stats.record_refused();
    }

    pub fn send(
        &mut self,
        host: &mut impl Host,
        header: u64,
        payload: u64,
        length: u32,
    ) -> Result<Vec<u8>, SendError> {
        let payload_bytes = usize::try_from(length).unwrap_or(usize::MAX);
        if payload_bytes > MAX_PAYLOAD_BYTES {
            return Err(SendError::Oversized { length: payload_bytes });
        }
        let mut packet = vec![0; HEADER_BYTES + payload_bytes];
        let (header_bytes, body) = packet.split_at_mut(HEADER_BYTES);
        host.read_guest(header, header_bytes)?;
        if !body.is_empty() {
            host.read_guest(payload, body)?;
        }
        self.stats.record_sent(packet.len());
        Ok(packet)
    }

    #[must_use]
    pub fn rx_len(&self) -> usize {
        self.queue.front().map_or(0, Vec::len)
    }

    pub fn recv(&mut self, host: &mut impl Host, buffer: u64, max: u32) -> Result<usize, GuestFault> {
        let Some(packet) = self.queue.front() else {
            return Ok(0);
        };
        let length = packet.len();
        if buffer != NO_BUFFER {
            let taken = length.min(usize::try_from(max).unwrap_or(usize::MAX));
            host.write_guest(buffer, &packet[..taken])?;
            self.stats.record_taken(length);
        }
        self.queue.pop_front();
        Ok(length)
    }

    pub fn close(&mut self) {
        self.closed = true;
        self.queue = VecDeque::new();
    }
}

#[cfg(test)]
mod tests {
    use device_kit::fake::FakeHost;

    use super::*;

    const MEMORY_BYTES: usize = 4096;
    const HEADER_AT: u64 = 64;
    const PAYLOAD_AT: u64 = 256;
    const BUFFER: u64 = 512;
    const GUEST_CID: u32 = 3;
    const RX_MAX: u32 = 32000;
    const ROOM: u32 = 4096;

    fn host() -> FakeHost {
        FakeHost::with_memory(MEMORY_BYTES)
    }

    fn offered() -> VsockDevice {
        VsockDevice::new(true)
    }

    fn address(offset: u64) -> usize {
        usize::try_from(offset).unwrap()
    }

    fn place(host: &mut FakeHost, at: u64, bytes: &[u8]) {
        let start = address(at);
        host.memory[start..start + bytes.len()].copy_from_slice(bytes);
    }

    fn bytes(count: usize, seed: u8) -> Vec<u8> {
        (0..count).map(|index| u8::try_from(index % 251).unwrap().wrapping_add(seed)).collect()
    }

    #[test]
    fn answers_the_init_by_whether_it_is_offered_and_remembers_the_asking() {
        let mut absent = VsockDevice::new(false);
        assert!(!absent.init(GUEST_CID, RX_MAX));
        assert!(absent.probed());
        assert_eq!((absent.guest_cid(), absent.rx_max()), (0, 0));
        let mut device = offered();
        assert!(!device.probed());
        assert!(device.init(GUEST_CID, RX_MAX));
        assert_eq!((device.probed(), device.guest_cid(), device.rx_max()), (true, GUEST_CID, RX_MAX));
    }

    #[test]
    fn a_restore_takes_the_saved_values_and_counts_as_probed() {
        let mut device = offered();
        device.restore(GUEST_CID, RX_MAX);
        assert_eq!((device.probed(), device.guest_cid(), device.rx_max()), (true, GUEST_CID, RX_MAX));
    }

    #[test]
    fn a_saved_restore_takes_only_whole_thirty_two_bit_numbers_and_otherwise_changes_nothing() {
        let mut device = offered();
        assert!(device.restore_saved(f64::from(GUEST_CID), f64::from(RX_MAX)));
        for (cid, rx_max) in
            [(-1.0, 1.0), (1.0, 4_294_967_296.0), (1.5, 1.0), (f64::NAN, 1.0), (1.0, f64::INFINITY)]
        {
            assert!(!device.restore_saved(cid, rx_max), "{cid} {rx_max}");
        }
        assert_eq!((device.guest_cid(), device.rx_max()), (GUEST_CID, RX_MAX));
        let mut fresh = offered();
        assert!(!fresh.restore_saved(-1.0, 1.0));
        assert!(!fresh.probed());
    }

    #[test]
    fn copies_the_header_and_the_payload_of_a_guest_packet_in_one_buffer() {
        let mut host = host();
        let (header, payload) = (bytes(HEADER_BYTES, 1), bytes(10, 100));
        place(&mut host, HEADER_AT, &header);
        place(&mut host, PAYLOAD_AT, &payload);
        let mut device = offered();
        let packet = device.send(&mut host, HEADER_AT, PAYLOAD_AT, 10).unwrap();
        assert_eq!(packet, [header, payload].concat());
        assert_eq!(device.stats().from_guest, 1);
        assert_eq!(device.stats().from_guest_bytes, 54);
    }

    #[test]
    fn a_packet_without_payload_never_reads_the_payload_address() {
        let mut host = host();
        place(&mut host, HEADER_AT, &bytes(HEADER_BYTES, 1));
        let mut device = offered();
        let packet = device.send(&mut host, HEADER_AT, u64::MAX, 0).unwrap();
        assert_eq!(packet.len(), HEADER_BYTES);
    }

    #[test]
    fn refuses_a_packet_whose_buffers_the_guest_does_not_have_and_counts_nothing() {
        let mut host = host();
        let mut device = offered();
        let past_the_end = u64::try_from(MEMORY_BYTES - 1).unwrap();
        let header_fault = SendError::Fault(GuestFault { address: past_the_end, length: HEADER_BYTES });
        assert_eq!(device.send(&mut host, past_the_end, PAYLOAD_AT, 0), Err(header_fault));
        let payload_fault = SendError::Fault(GuestFault { address: u64::MAX, length: 4 });
        assert_eq!(device.send(&mut host, HEADER_AT, u64::MAX, 4), Err(payload_fault));
        assert_eq!(device.stats(), Stats::default());
    }

    #[test]
    fn refuses_a_payload_larger_than_any_packet_before_allocating_for_it() {
        let mut host = host();
        let mut device = offered();
        let size = u32::try_from(MAX_PAYLOAD_BYTES + 1).unwrap();
        let oversized = SendError::Oversized { length: MAX_PAYLOAD_BYTES + 1 };
        assert_eq!(device.send(&mut host, HEADER_AT, PAYLOAD_AT, size), Err(oversized));
        assert!(device.send(&mut host, HEADER_AT, PAYLOAD_AT, u32::MAX).is_err());
        assert_eq!(device.stats().from_guest, 0);
    }

    #[test]
    fn counts_a_refusal_without_taking_a_packet() {
        let mut device = offered();
        device.refuse();
        device.refuse();
        assert_eq!(device.stats(), Stats { refused: 2, ..Stats::default() });
    }

    #[test]
    fn hands_the_guest_its_packets_in_order_and_raises_for_each() {
        let mut host = host();
        let mut device = offered();
        let (first, second) = (bytes(50, 1), bytes(HEADER_BYTES, 7));
        device.deliver(&mut host, first.clone());
        device.deliver(&mut host, second.clone());
        assert_eq!((device.queued(), host.raised, device.rx_len()), (2, 2, 50));
        assert_eq!(device.recv(&mut host, BUFFER, ROOM).unwrap(), 50);
        assert_eq!(host.memory[address(BUFFER)..address(BUFFER) + 50], first);
        assert_eq!(device.rx_len(), HEADER_BYTES);
        assert_eq!(device.recv(&mut host, BUFFER, ROOM).unwrap(), HEADER_BYTES);
        assert_eq!(host.memory[address(BUFFER)..address(BUFFER) + HEADER_BYTES], second);
        assert_eq!((device.queued(), device.rx_len()), (0, 0));
        assert_eq!((device.stats().to_guest, device.stats().to_guest_bytes), (2, 94));
    }

    #[test]
    fn copies_at_most_the_room_the_guest_offers_and_still_reports_the_whole_packet() {
        let mut host = host();
        let mut device = offered();
        let packet = bytes(60, 3);
        device.deliver(&mut host, packet.clone());
        assert_eq!(device.recv(&mut host, BUFFER, 10).unwrap(), 60);
        let start = address(BUFFER);
        assert_eq!(host.memory[start..start + 10], packet[..10]);
        assert_eq!(host.memory[start + 10..start + 60], [0; 50]);
        assert_eq!(device.stats().to_guest_bytes, 60);
    }

    #[test]
    fn a_receive_without_a_buffer_drops_the_packet_unseen_and_uncounted() {
        let mut host = host();
        let mut device = offered();
        device.deliver(&mut host, bytes(60, 3));
        assert_eq!(device.recv(&mut host, 0, 0).unwrap(), 60);
        assert_eq!((device.queued(), device.stats()), (0, Stats::default()));
        assert!(host.memory.iter().all(|byte| *byte == 0));
    }

    #[test]
    fn a_receive_with_nothing_queued_answers_zero_without_touching_memory() {
        let mut host = host();
        let mut device = offered();
        assert_eq!(device.recv(&mut host, u64::MAX, ROOM).unwrap(), 0);
        assert_eq!(device.stats(), Stats::default());
    }

    #[test]
    fn keeps_the_packet_when_the_guest_names_a_buffer_it_does_not_have() {
        let mut host = host();
        let mut device = offered();
        device.deliver(&mut host, bytes(60, 3));
        let fault = GuestFault { address: u64::MAX, length: 60 };
        assert_eq!(device.recv(&mut host, u64::MAX, ROOM), Err(fault));
        assert_eq!((device.queued(), device.stats().to_guest), (1, 0));
        assert_eq!(device.recv(&mut host, BUFFER, ROOM).unwrap(), 60);
    }

    #[test]
    fn a_device_that_is_not_offered_queues_and_raises_nothing() {
        let mut host = host();
        let mut device = VsockDevice::new(false);
        device.deliver(&mut host, bytes(60, 3));
        assert_eq!((device.queued(), host.raised), (0, 0));
    }

    #[test]
    fn closing_drops_what_is_queued_and_ignores_later_packets() {
        let mut host = host();
        let mut device = offered();
        device.deliver(&mut host, bytes(60, 3));
        device.close();
        device.deliver(&mut host, bytes(60, 3));
        assert_eq!((device.queued(), device.rx_len(), host.raised), (0, 0, 1));
    }

    #[test]
    fn an_empty_packet_stays_at_the_head_until_the_guest_drops_it() {
        let mut host = host();
        let mut device = offered();
        device.deliver(&mut host, Vec::new());
        device.deliver(&mut host, bytes(HEADER_BYTES, 1));
        assert_eq!((device.queued(), device.rx_len()), (2, 0));
        assert_eq!(device.recv(&mut host, 0, 0).unwrap(), 0);
        assert_eq!((device.queued(), device.rx_len()), (1, HEADER_BYTES));
    }
}
