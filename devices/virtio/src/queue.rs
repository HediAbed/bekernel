use device_kit::GuestFault;

use crate::chain::{Buffer, Chain, PopError};
use crate::guest::{Memory, contains, read_u16};

const DESCRIPTOR_LENGTH: usize = 16;
const DESCRIPTOR_BYTES: u64 = DESCRIPTOR_LENGTH as u64;
const MAX_CHAIN_BYTES: u64 = 1 << 26;
const ADDRESS_AT: usize = 0;
const LENGTH_AT: usize = 8;
const FLAGS_AT: usize = 12;
const NEXT_AT: usize = 14;
const ADDRESS_BYTES: usize = 8;
const LENGTH_BYTES: usize = 4;
const WORD_BYTES: usize = 2;
const AVAIL_FLAGS_AT: u64 = 0;
const AVAIL_INDEX_AT: u64 = 2;
const AVAIL_RING_AT: u64 = 4;
const AVAIL_ENTRY_BYTES: u64 = 2;
const AVAIL_TRAILER_BYTES: u64 = 6;
const USED_INDEX_AT: u64 = 2;
const USED_RING_AT: u64 = 4;
const USED_ENTRY_BYTES: u64 = 8;
const USED_TRAILER_BYTES: u64 = 6;
const DESCRIPTOR_NEXT: u16 = 1;
const DESCRIPTOR_WRITE: u16 = 2;
const DESCRIPTOR_INDIRECT: u16 = 4;
const AVAIL_NO_INTERRUPT: u16 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    pub num: u32,
    pub desc: u64,
    pub avail: u64,
    pub used: u64,
}

impl Geometry {
    #[must_use]
    pub fn fits(&self, size: u64) -> bool {
        let num = u64::from(self.num);
        contains(size, self.desc, DESCRIPTOR_BYTES * num)
            && contains(size, self.avail, AVAIL_TRAILER_BYTES + AVAIL_ENTRY_BYTES * num)
            && contains(size, self.used, USED_TRAILER_BYTES + USED_ENTRY_BYTES * num)
    }
}

#[derive(Debug, Clone, Copy)]
struct Descriptor {
    address: u64,
    length: u32,
    flags: u16,
    next: u16,
}

fn field<const LENGTH: usize>(bytes: &[u8], at: usize) -> [u8; LENGTH] {
    let mut field = [0; LENGTH];
    field.copy_from_slice(&bytes[at..at + LENGTH]);
    field
}

impl Descriptor {
    fn decode(bytes: &[u8]) -> Self {
        Self {
            address: u64::from_le_bytes(field::<ADDRESS_BYTES>(bytes, ADDRESS_AT)),
            length: u32::from_le_bytes(field::<LENGTH_BYTES>(bytes, LENGTH_AT)),
            flags: u16::from_le_bytes(field::<WORD_BYTES>(bytes, FLAGS_AT)),
            next: u16::from_le_bytes(field::<WORD_BYTES>(bytes, NEXT_AT)),
        }
    }

    fn validate(&self, size: u64) -> Result<(), PopError> {
        if self.flags & DESCRIPTOR_INDIRECT != 0 {
            return Err(PopError::IndirectDescriptor);
        }
        if !contains(size, self.address, u64::from(self.length)) {
            return Err(PopError::BufferOutsideMemory { address: self.address, length: self.length });
        }
        Ok(())
    }

    fn buffer(&self) -> Buffer {
        Buffer { address: self.address, length: self.length }
    }

    fn is_writable(&self) -> bool {
        self.flags & DESCRIPTOR_WRITE != 0
    }

    fn continues(&self) -> bool {
        self.flags & DESCRIPTOR_NEXT != 0
    }
}

#[derive(Debug, Clone, Copy)]
struct Totals {
    limit: u64,
    readable: u64,
    writable: u64,
}

impl Totals {
    fn add(&mut self, descriptor: &Descriptor) -> Result<(), PopError> {
        let total = if descriptor.is_writable() { &mut self.writable } else { &mut self.readable };
        *total += u64::from(descriptor.length);
        if *total > self.limit {
            return Err(PopError::ChainTooLong { bytes: *total, limit: self.limit });
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct Queue {
    geometry: Geometry,
    last_avail: u16,
    alive: bool,
}

impl Queue {
    #[must_use]
    pub fn new(geometry: Geometry, last_avail: u16) -> Self {
        Self { geometry, last_avail, alive: true }
    }

    #[must_use]
    pub fn alive(&self) -> bool {
        self.alive
    }

    pub fn set_alive(&mut self, alive: bool) {
        self.alive = alive;
    }

    #[must_use]
    pub fn last_avail(&self) -> u16 {
        self.last_avail
    }

    pub fn set_last_avail(&mut self, value: u16) {
        self.last_avail = value;
    }

    pub fn pending(&self, memory: &mut impl Memory) -> Result<u16, GuestFault> {
        let available = memory.load_index(self.geometry.avail.saturating_add(AVAIL_INDEX_AT))?;
        Ok(available.wrapping_sub(self.last_avail))
    }

    pub fn no_interrupt(&self, memory: &mut impl Memory) -> Result<bool, GuestFault> {
        Ok(read_u16(memory, self.geometry.avail.saturating_add(AVAIL_FLAGS_AT))? & AVAIL_NO_INTERRUPT != 0)
    }

    fn table(&self, memory: &mut impl Memory) -> Result<Vec<u8>, GuestFault> {
        let length = usize::try_from(u64::from(self.geometry.num) * DESCRIPTOR_BYTES).unwrap_or(usize::MAX);
        let fault = GuestFault { address: self.geometry.desc, length };
        let mut table = Vec::new();
        table.try_reserve_exact(length).map_err(|_| fault)?;
        table.resize(length, 0);
        memory.read_guest(self.geometry.desc, &mut table)?;
        Ok(table)
    }

    fn walk(&self, memory: &mut impl Memory, head: u16) -> Result<Chain, PopError> {
        let table = self.table(memory)?;
        let size = memory.size();
        let mut totals = Totals { limit: size.min(MAX_CHAIN_BYTES), readable: 0, writable: 0 };
        let mut chain = Chain::new(head);
        let mut index = head;
        for _ in 0..self.geometry.num {
            let bytes = table
                .as_chunks::<DESCRIPTOR_LENGTH>()
                .0
                .get(usize::from(index))
                .ok_or(PopError::HeadOutOfRange { head: index })?;
            let descriptor = Descriptor::decode(bytes);
            descriptor.validate(size)?;
            chain.attach(descriptor.buffer(), descriptor.is_writable())?;
            totals.add(&descriptor)?;
            if !descriptor.continues() {
                return Ok(chain);
            }
            if u32::from(descriptor.next) >= self.geometry.num {
                return Err(PopError::NextOutOfRange { next: descriptor.next });
            }
            index = descriptor.next;
        }
        Err(PopError::DescriptorLoop { head })
    }

    fn head_at(&self, memory: &mut impl Memory) -> Result<u16, GuestFault> {
        let slot = u64::from(self.last_avail) % u64::from(self.geometry.num);
        read_u16(memory, self.geometry.avail.saturating_add(AVAIL_RING_AT + AVAIL_ENTRY_BYTES * slot))
    }

    pub fn pop(&mut self, memory: &mut impl Memory) -> Result<Option<Chain>, PopError> {
        if !self.alive || self.geometry.num == 0 || self.pending(memory)? == 0 {
            return Ok(None);
        }
        let head = self.head_at(memory)?;
        self.last_avail = self.last_avail.wrapping_add(1);
        if u32::from(head) >= self.geometry.num {
            return Err(PopError::HeadOutOfRange { head });
        }
        self.walk(memory, head).map(Some)
    }

    pub fn push(&self, memory: &mut impl Memory, head: u32, length: u32) -> Result<(), GuestFault> {
        let index_at = self.geometry.used.saturating_add(USED_INDEX_AT);
        let index = memory.load_index(index_at)?;
        let fault = GuestFault {
            address: self.geometry.used,
            length: usize::try_from(USED_ENTRY_BYTES).unwrap_or(usize::MAX),
        };
        let slot = u64::from(index).checked_rem(u64::from(self.geometry.num)).ok_or(fault)?;
        let element = self.geometry.used.saturating_add(USED_RING_AT + USED_ENTRY_BYTES * slot);
        let [head_0, head_1, head_2, head_3] = head.to_le_bytes();
        let [length_0, length_1, length_2, length_3] = length.to_le_bytes();
        let used = [head_0, head_1, head_2, head_3, length_0, length_1, length_2, length_3];
        memory.write_guest(element, &used)?;
        memory.store_index(index_at, index.wrapping_add(1))
    }
}

#[cfg(test)]
mod tests {
    use device_kit::Host;

    use super::*;
    use crate::guest::fake::FakeMemory;

    const MEMORY_BYTES: usize = 4096;
    const NUM: u32 = 4;
    const GEOMETRY: Geometry = Geometry { num: NUM, desc: 0, avail: 256, used: 512 };
    const PAYLOAD: u64 = 1024;
    const FLAG_NEXT: u16 = 1;
    const FLAG_WRITE: u16 = 2;
    const FLAG_INDIRECT: u16 = 4;

    fn describe(memory: &mut FakeMemory, index: u64, address: u64, length: u32, flags: u16, next: u16) {
        let at = index * DESCRIPTOR_BYTES;
        memory.put_u64(at, address);
        memory.put_u32(at + 8, length);
        memory.put_u16(at + 12, flags);
        memory.put_u16(at + 14, next);
    }

    fn offer(memory: &mut FakeMemory, slot: u64, head: u16, published: u16) {
        memory.put_u16(GEOMETRY.avail + AVAIL_RING_AT + 2 * slot, head);
        memory.put_u16(GEOMETRY.avail + AVAIL_INDEX_AT, published);
    }

    fn setup() -> (Queue, FakeMemory) {
        (Queue::new(GEOMETRY, 0), FakeMemory::with_size(MEMORY_BYTES))
    }

    #[test]
    fn pops_a_readable_then_writable_chain_and_counts_it() {
        let (mut queue, mut memory) = setup();
        describe(&mut memory, 0, PAYLOAD, 8, FLAG_NEXT, 2);
        describe(&mut memory, 2, PAYLOAD + 8, 16, FLAG_WRITE, 0);
        offer(&mut memory, 0, 0, 1);
        let chain = queue.pop(&mut memory).unwrap().unwrap();
        assert_eq!(chain.head, 0);
        assert_eq!(chain.readable, vec![Buffer { address: PAYLOAD, length: 8 }]);
        assert_eq!(chain.writable, vec![Buffer { address: PAYLOAD + 8, length: 16 }]);
        assert_eq!(queue.last_avail(), 1);
        assert_eq!(queue.pop(&mut memory).unwrap(), None);
    }

    #[test]
    fn follows_the_ring_slot_of_the_taken_count() {
        let (mut queue, mut memory) = setup();
        describe(&mut memory, 3, PAYLOAD, 1, 0, 0);
        queue.set_last_avail(u16::MAX);
        offer(&mut memory, u64::from(u16::MAX) % u64::from(NUM), 3, 0);
        assert_eq!(queue.pending(&mut memory), Ok(1));
        assert_eq!(queue.pop(&mut memory).unwrap().unwrap().head, 3);
        assert_eq!(queue.last_avail(), 0);
    }

    #[test]
    fn a_head_past_the_queue_is_consumed_and_refused() {
        let (mut queue, mut memory) = setup();
        offer(&mut memory, 0, u16::try_from(NUM).unwrap(), 1);
        assert_eq!(queue.pop(&mut memory), Err(PopError::HeadOutOfRange { head: 4 }));
        assert_eq!(queue.last_avail(), 1);
    }

    #[test]
    fn a_descriptor_loop_ends_in_an_error() {
        let (mut queue, mut memory) = setup();
        describe(&mut memory, 0, PAYLOAD, 1, FLAG_NEXT, 1);
        describe(&mut memory, 1, PAYLOAD, 1, FLAG_NEXT, 0);
        offer(&mut memory, 0, 0, 1);
        assert_eq!(queue.pop(&mut memory), Err(PopError::DescriptorLoop { head: 0 }));
    }

    #[test]
    fn a_chain_as_long_as_the_queue_is_a_loop_unless_it_ends() {
        let (mut queue, mut memory) = setup();
        for index in 0..u64::from(NUM) {
            let last = index + 1 == u64::from(NUM);
            let flags = if last { 0 } else { FLAG_NEXT };
            describe(&mut memory, index, PAYLOAD, 1, flags, u16::try_from(index + 1).unwrap());
        }
        offer(&mut memory, 0, 0, 1);
        assert_eq!(queue.pop(&mut memory).unwrap().unwrap().readable.len(), NUM as usize);
    }

    #[test]
    fn refuses_indirect_outside_and_misordered_descriptors() {
        let (mut queue, mut memory) = setup();
        describe(&mut memory, 0, PAYLOAD, 1, FLAG_INDIRECT, 0);
        offer(&mut memory, 0, 0, 1);
        assert_eq!(queue.pop(&mut memory), Err(PopError::IndirectDescriptor));
        describe(&mut memory, 1, MEMORY_BYTES as u64 - 1, 2, 0, 0);
        offer(&mut memory, 1, 1, 2);
        assert_eq!(
            queue.pop(&mut memory),
            Err(PopError::BufferOutsideMemory { address: MEMORY_BYTES as u64 - 1, length: 2 })
        );
        describe(&mut memory, 2, PAYLOAD, 1, FLAG_WRITE | FLAG_NEXT, 3);
        describe(&mut memory, 3, PAYLOAD, 1, 0, 0);
        offer(&mut memory, 2, 2, 3);
        assert_eq!(queue.pop(&mut memory), Err(PopError::ReadableAfterWritable));
    }

    #[test]
    fn a_next_past_the_queue_is_refused() {
        let (mut queue, mut memory) = setup();
        describe(&mut memory, 0, PAYLOAD, 1, FLAG_NEXT, 4);
        offer(&mut memory, 0, 0, 1);
        assert_eq!(queue.pop(&mut memory), Err(PopError::NextOutOfRange { next: 4 }));
    }

    #[test]
    fn a_buffer_ending_at_the_last_byte_is_inside() {
        let (mut queue, mut memory) = setup();
        describe(&mut memory, 0, u64::MAX, 1, 0, 0);
        offer(&mut memory, 0, 0, 1);
        assert!(matches!(queue.pop(&mut memory), Err(PopError::BufferOutsideMemory { .. })));
        describe(&mut memory, 1, MEMORY_BYTES as u64 - 2, 2, 0, 0);
        offer(&mut memory, 1, 1, 2);
        assert!(queue.pop(&mut memory).unwrap().is_some());
    }

    #[test]
    fn a_dead_queue_pops_nothing() {
        let (mut queue, mut memory) = setup();
        describe(&mut memory, 0, PAYLOAD, 1, 0, 0);
        offer(&mut memory, 0, 0, 1);
        queue.set_alive(false);
        assert_eq!(queue.pop(&mut memory), Ok(None));
        assert_eq!(queue.last_avail(), 0);
    }

    #[test]
    fn rings_outside_memory_are_faults_not_panics() {
        let mut memory = FakeMemory::with_size(MEMORY_BYTES);
        let geometry = Geometry { num: NUM, desc: u64::MAX, avail: u64::MAX, used: u64::MAX };
        let mut queue = Queue::new(geometry, 0);
        assert!(queue.pending(&mut memory).is_err());
        assert!(queue.no_interrupt(&mut memory).is_err());
        assert!(queue.push(&mut memory, 0, 0).is_err());
        assert!(matches!(queue.pop(&mut memory), Err(PopError::Ring(_))));
        let empty = Queue::new(Geometry { num: 0, ..GEOMETRY }, 0);
        let mut empty = empty;
        assert_eq!(empty.pop(&mut memory), Ok(None));
    }

    #[derive(Debug)]
    struct Probe {
        inner: FakeMemory,
        reads: usize,
        size: u64,
    }

    impl Probe {
        fn over(inner: FakeMemory) -> Self {
            let size = inner.size();
            Self { inner, reads: 0, size }
        }
    }

    impl Host for Probe {
        fn write_guest(&mut self, address: u64, bytes: &[u8]) -> Result<(), GuestFault> {
            self.inner.write_guest(address, bytes)
        }

        fn read_guest(&mut self, address: u64, target: &mut [u8]) -> Result<(), GuestFault> {
            self.reads += 1;
            self.inner.read_guest(address, target)
        }

        fn raise(&mut self) {
            self.inner.raise();
        }

        fn import_failed(&mut self) -> bool {
            self.inner.import_failed()
        }
    }

    impl Memory for Probe {
        fn size(&self) -> u64 {
            self.size
        }

        fn load_index(&mut self, address: u64) -> Result<u16, GuestFault> {
            self.inner.load_index(address)
        }

        fn store_index(&mut self, address: u64, value: u16) -> Result<(), GuestFault> {
            self.inner.store_index(address, value)
        }
    }

    #[test]
    fn reads_the_descriptor_table_in_one_piece_whatever_the_chain_length() {
        let (mut queue, memory) = setup();
        let mut counting = Probe::over(memory);
        for index in 0..u64::from(NUM) {
            let flags = if index + 1 == u64::from(NUM) { 0 } else { FLAG_NEXT };
            describe(&mut counting.inner, index, PAYLOAD, 1, flags, u16::try_from(index + 1).unwrap());
        }
        offer(&mut counting.inner, 0, 0, 1);
        assert_eq!(queue.pop(&mut counting).unwrap().unwrap().readable.len(), NUM as usize);
        assert_eq!(counting.reads, 2);
    }

    #[test]
    fn a_descriptor_table_outside_memory_is_a_ring_fault() {
        let mut memory = FakeMemory::with_size(MEMORY_BYTES);
        let mut far = Queue::new(Geometry { desc: MEMORY_BYTES as u64 - 16, ..GEOMETRY }, 0);
        offer(&mut memory, 0, 0, 1);
        assert!(matches!(far.pop(&mut memory), Err(PopError::Ring(_))));
        assert_eq!(far.last_avail(), 1);
    }

    #[test]
    fn refuses_a_chain_that_reads_more_bytes_in_all_than_memory_holds() {
        let (mut queue, mut memory) = setup();
        let whole = u32::try_from(MEMORY_BYTES).unwrap();
        describe(&mut memory, 0, 0, whole, FLAG_NEXT, 1);
        describe(&mut memory, 1, 0, 1, 0, 0);
        offer(&mut memory, 0, 0, 1);
        let limit = MEMORY_BYTES as u64;
        assert_eq!(queue.pop(&mut memory), Err(PopError::ChainTooLong { bytes: limit + 1, limit }));
        assert_eq!(queue.last_avail(), 1);
    }

    #[test]
    fn counts_the_writable_bytes_apart_from_the_readable_ones() {
        let (mut queue, mut memory) = setup();
        let whole = u32::try_from(MEMORY_BYTES).unwrap();
        describe(&mut memory, 0, 0, whole, FLAG_NEXT, 1);
        describe(&mut memory, 1, 0, whole, FLAG_WRITE | FLAG_NEXT, 2);
        describe(&mut memory, 2, 0, 1, FLAG_WRITE, 0);
        offer(&mut memory, 0, 0, 1);
        let limit = MEMORY_BYTES as u64;
        assert_eq!(queue.pop(&mut memory), Err(PopError::ChainTooLong { bytes: limit + 1, limit }));
        describe(&mut memory, 2, 0, 0, FLAG_WRITE, 0);
        offer(&mut memory, 1, 0, 2);
        assert!(queue.pop(&mut memory).unwrap().is_some());
    }

    #[test]
    fn never_lets_a_chain_pass_the_named_limit_even_in_a_huge_memory() {
        let (mut queue, memory) = setup();
        let mut roomy = Probe::over(memory);
        roomy.size = u64::MAX;
        let half = u32::try_from(MAX_CHAIN_BYTES / 2).unwrap();
        describe(&mut roomy.inner, 0, 0, half, FLAG_NEXT, 1);
        describe(&mut roomy.inner, 1, half.into(), half, FLAG_NEXT, 2);
        describe(&mut roomy.inner, 2, 0, 1, 0, 0);
        offer(&mut roomy.inner, 0, 0, 1);
        let refused = PopError::ChainTooLong { bytes: MAX_CHAIN_BYTES + 1, limit: MAX_CHAIN_BYTES };
        assert_eq!(queue.pop(&mut roomy), Err(refused));
    }

    #[test]
    fn pushes_the_used_element_before_publishing_the_index() {
        let (queue, mut memory) = setup();
        memory.put_u16(GEOMETRY.used + USED_INDEX_AT, 5);
        queue.push(&mut memory, 2, 77).unwrap();
        let element = GEOMETRY.used + USED_RING_AT + USED_ENTRY_BYTES;
        assert_eq!((memory.u32_at(element), memory.u32_at(element + 4)), (2, 77));
        assert_eq!(memory.u16_at(GEOMETRY.used + USED_INDEX_AT), 6);
    }

    #[test]
    fn the_used_index_wraps_at_sixteen_bits() {
        let (queue, mut memory) = setup();
        memory.put_u16(GEOMETRY.used + USED_INDEX_AT, u16::MAX);
        queue.push(&mut memory, 0, 0).unwrap();
        assert_eq!(memory.u16_at(GEOMETRY.used + USED_INDEX_AT), 0);
    }

    #[test]
    fn reports_the_driver_request_for_no_interrupts() {
        let (queue, mut memory) = setup();
        assert_eq!(queue.no_interrupt(&mut memory), Ok(false));
        memory.put_u16(GEOMETRY.avail, 3);
        assert_eq!(queue.no_interrupt(&mut memory), Ok(true));
    }

    #[test]
    fn geometry_must_fit_every_ring_including_the_trailers() {
        let geometry = Geometry { num: NUM, desc: 0, avail: 64, used: 128 };
        assert!(geometry.fits(166));
        assert!(!geometry.fits(165));
        assert!(!Geometry { desc: u64::MAX, ..geometry }.fits(u64::MAX));
    }
}
