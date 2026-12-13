use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use device_kit::{GuestFault, Host};

use crate::disk::{Backend, DiskFacts, Job, Started};
use crate::refusal::Refusal;
use crate::request::{Header, Operation, STATUS_AT, Segment, SegmentList};
use crate::stats::Stats;

const NO_REQUEST: u64 = 0;
const SUCCESS: i32 = 0;
const SYNCHRONOUS_STATUS: i32 = 0;
const PENDING_STATUS: i32 = 1;
pub const MAX_DEVICES: usize = 16;
const QUEUE_DEPTH: usize = 32;
pub const MAX_OUTSTANDING: usize = MAX_DEVICES * QUEUE_DEPTH;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Submitted {
    Done,
    Pending,
}

impl Submitted {
    #[must_use]
    pub const fn status(self) -> i32 {
        match self {
            Self::Done => SYNCHRONOUS_STATUS,
            Self::Pending => PENDING_STATUS,
        }
    }
}

#[derive(Debug, Default)]
pub struct BlockHost {
    stats: Cell<Stats>,
    inflight: Cell<u32>,
    completed: RefCell<VecDeque<u64>>,
}

fn answered<T>(host: &mut impl Host, value: T) -> Result<T, Refusal> {
    if host.import_failed() { Err(Refusal::ImportFailed) } else { Ok(value) }
}

fn facts_of(host: &mut impl Host, backend: &mut impl Backend, device: u32) -> Result<DiskFacts, Refusal> {
    let facts = backend.facts(device);
    answered(host, facts)?.ok_or(Refusal::NoDisk)
}

pub fn report_info(
    host: &mut impl Host,
    backend: &mut impl Backend,
    device: u32,
    address: u64,
) -> Result<(), Refusal> {
    let facts = facts_of(host, backend, device)?;
    host.write_guest(address, &facts.info())?;
    Ok(())
}

impl BlockHost {
    #[must_use]
    pub fn stats(&self) -> Stats {
        self.stats.get()
    }

    #[must_use]
    pub fn inflight(&self) -> u32 {
        self.inflight.get()
    }

    #[must_use]
    pub fn completed(&self) -> Vec<u64> {
        self.completed.borrow().iter().copied().collect()
    }

    fn outstanding(&self) -> usize {
        let inflight = usize::try_from(self.inflight.get()).unwrap_or(usize::MAX);
        inflight.saturating_add(self.completed.borrow().len())
    }

    fn record(&self, change: impl FnOnce(&mut Stats)) {
        let mut stats = self.stats.get();
        change(&mut stats);
        self.stats.set(stats);
    }

    fn started(&self, started: Started) -> Result<Submitted, Refusal> {
        match started {
            Started::Done => Ok(Submitted::Done),
            Started::Pending => {
                self.record(Stats::record_asynchronous);
                self.inflight.set(self.inflight.get().saturating_add(1));
                Ok(Submitted::Pending)
            }
            Started::Unsupported => Err(Refusal::Unsupported),
            Started::Failed => Err(Refusal::Failed),
        }
    }

    fn segments_of(
        host: &mut impl Host,
        backend: &mut impl Backend,
        request: u64,
        header: &Header,
    ) -> Result<Vec<Segment>, Refusal> {
        let guest_bytes = backend.guest_bytes();
        let guest_bytes = answered(host, guest_bytes)?;
        SegmentList::locate(request, header.segment_count, guest_bytes)?.read(host, guest_bytes)
    }

    pub fn submit(
        &self,
        host: &mut impl Host,
        backend: &mut impl Backend,
        request: u64,
    ) -> Result<Submitted, Refusal> {
        let header = Header::read(host, request)?;
        let facts = facts_of(host, backend, header.device)?;
        let operation = Operation::from_code(header.operation);
        let offset = header.offset_within(facts.size, operation)?;
        let operation = operation.ok_or(Refusal::Unsupported)?;
        let segments = if operation.moves_data() {
            Self::segments_of(host, backend, request, &header)?
        } else {
            Vec::new()
        };
        if operation == Operation::Write && facts.read_only {
            return Err(Refusal::ReadOnly);
        }
        if self.outstanding() >= MAX_OUTSTANDING {
            return Err(Refusal::Busy);
        }
        self.record(|stats| stats.record(operation, header.bytes));
        let (device, bytes) = (header.device, header.bytes);
        let job = Job { device, operation, request, offset, bytes, segments: &segments };
        let started = backend.start(&job);
        self.started(answered(host, started)?)
    }

    pub fn complete(&self, host: &mut impl Host, request: u64, failed: bool) -> Result<(), GuestFault> {
        self.inflight.set(self.inflight.get().saturating_sub(1));
        let status = if failed { Refusal::Failed.status() } else { SUCCESS };
        host.write_guest(request.saturating_add(STATUS_AT), &status.to_le_bytes())?;
        self.completed.borrow_mut().push_back(request);
        host.raise();
        Ok(())
    }

    pub fn reap(&self) -> u64 {
        self.completed.borrow_mut().pop_front().unwrap_or(NO_REQUEST)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use device_kit::fake::FakeHost;

    use super::*;
    use crate::disk::{DEFAULT_BLOCK_SIZE, DiskFacts, FLAG_READ_ONLY};
    use crate::request::MAX_SEGMENTS;
    use crate::wire::{put_u32, put_u64, u32_at, u64_at};

    const MEMORY_BYTES: usize = 16384;
    const REQUEST: u64 = 256;
    const SECOND_REQUEST: u64 = 4096;
    const INFO_AT: u64 = 8192;
    const DISK_BYTES: u64 = 1 << 20;
    const SECTOR: u64 = 8;
    const BYTES: u64 = 1024;
    const FIRST: Segment = Segment { address: 9000, length: 512 };
    const SECOND: Segment = Segment { address: 10000, length: 512 };
    const SEGMENT_LIST_OFFSET: usize = 32;
    const SEGMENT_BYTES: usize = 16;
    const READ_ONLY: u64 = 1;
    const STATUS_OFFSET: usize = 28;
    const DISCARD_FLAGS: u32 = 4;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Recorded {
        device: u32,
        operation: Operation,
        request: u64,
        offset: u64,
        bytes: u64,
        segments: Vec<Segment>,
    }

    #[derive(Debug, Default)]
    struct FakeDisks {
        disks: Vec<DiskFacts>,
        guest_bytes: u64,
        answers: VecDeque<Started>,
        started: Vec<Recorded>,
    }

    impl Backend for FakeDisks {
        fn facts(&mut self, device: u32) -> Option<DiskFacts> {
            self.disks.get(usize::try_from(device).ok()?).copied()
        }

        fn guest_bytes(&mut self) -> u64 {
            self.guest_bytes
        }

        fn start(&mut self, job: &Job<'_>) -> Started {
            self.started.push(Recorded {
                device: job.device,
                operation: job.operation,
                request: job.request,
                offset: job.offset,
                bytes: job.bytes,
                segments: job.segments.to_vec(),
            });
            self.answers.pop_front().unwrap_or(Started::Done)
        }
    }

    fn disks() -> FakeDisks {
        let writable =
            DiskFacts { size: DISK_BYTES, flags: DISCARD_FLAGS, read_only: false, block_size: None };
        let read_only = DiskFacts { read_only: true, block_size: Some(4096), ..writable };
        let guest_bytes = u64::try_from(MEMORY_BYTES).unwrap();
        FakeDisks { disks: vec![writable, read_only], guest_bytes, ..FakeDisks::default() }
    }

    fn at(address: u64) -> usize {
        usize::try_from(address).unwrap()
    }

    fn write_request(host: &mut FakeHost, address: u64, header: [u64; 3], segments: &[Segment]) {
        let memory = &mut host.memory[at(address)..];
        let [device, operation, sector] = header;
        put_u32(memory, 0, u32::try_from(device).unwrap());
        put_u32(memory, 4, u32::try_from(operation).unwrap());
        put_u64(memory, 8, sector);
        put_u64(memory, 16, BYTES);
        put_u32(memory, 24, u32::try_from(segments.len()).unwrap());
        for (index, segment) in segments.iter().enumerate() {
            let slot = SEGMENT_LIST_OFFSET + index * SEGMENT_BYTES;
            put_u64(memory, slot, segment.address);
            put_u64(memory, slot + 8, segment.length);
        }
    }

    fn setup(operation: Operation, sector: u64) -> (BlockHost, FakeHost, FakeDisks) {
        let mut host = FakeHost::with_memory(MEMORY_BYTES);
        write_request(&mut host, REQUEST, [0, u64::from(operation.code()), sector], &[FIRST, SECOND]);
        (BlockHost::default(), host, disks())
    }

    fn status_of(host: &FakeHost, request: u64) -> i32 {
        i32::from_le_bytes(host.memory[at(request) + STATUS_OFFSET..][..4].try_into().unwrap())
    }

    #[test]
    fn describes_a_disk_to_the_kernel() {
        let mut host = FakeHost::with_memory(MEMORY_BYTES);
        let mut backend = disks();
        report_info(&mut host, &mut backend, 0, INFO_AT).unwrap();
        let info = &host.memory[at(INFO_AT)..];
        assert_eq!(u64_at(info, 0), DISK_BYTES);
        assert_eq!(u32_at(info, 8), DISCARD_FLAGS);
        assert_eq!(u32_at(info, 12), DEFAULT_BLOCK_SIZE);
    }

    #[test]
    fn describes_a_read_only_disk_with_its_own_block_size() {
        let mut host = FakeHost::with_memory(MEMORY_BYTES);
        let mut backend = disks();
        report_info(&mut host, &mut backend, 1, INFO_AT).unwrap();
        let info = &host.memory[at(INFO_AT)..];
        assert_eq!(u32_at(info, 8), DISCARD_FLAGS | FLAG_READ_ONLY);
        assert_eq!(u32_at(info, 12), 4096);
    }

    #[test]
    fn refuses_to_describe_a_missing_disk_or_to_write_outside_memory() {
        let mut host = FakeHost::with_memory(MEMORY_BYTES);
        let mut backend = disks();
        assert_eq!(report_info(&mut host, &mut backend, 2, INFO_AT), Err(Refusal::NoDisk));
        assert_eq!(report_info(&mut host, &mut backend, u32::MAX, INFO_AT), Err(Refusal::NoDisk));
        let edge = u64::try_from(MEMORY_BYTES - 15).unwrap();
        assert!(matches!(report_info(&mut host, &mut backend, 0, edge), Err(Refusal::Fault(_))));
        assert!(host.memory.iter().all(|byte| *byte == 0));
    }

    #[test]
    fn hands_a_read_to_its_disk_with_the_bytes_and_segments_the_kernel_named() {
        let (block, mut host, mut backend) = setup(Operation::Read, SECTOR);
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Ok(Submitted::Done));
        let expected = Recorded {
            device: 0,
            operation: Operation::Read,
            request: REQUEST,
            offset: SECTOR * 512,
            bytes: BYTES,
            segments: vec![FIRST, SECOND],
        };
        assert_eq!(backend.started, [expected]);
        assert_eq!(block.stats(), Stats { reads: 1, bytes_read: BYTES, ..Stats::default() });
        assert_eq!(block.inflight(), 0);
        assert_eq!(host.raised, 0);
    }

    #[test]
    fn counts_a_write_and_hands_it_to_its_disk() {
        let (block, mut host, mut backend) = setup(Operation::Write, SECTOR);
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Ok(Submitted::Done));
        assert_eq!(backend.started[0].operation, Operation::Write);
        assert_eq!(block.stats(), Stats { writes: 1, bytes_written: BYTES, ..Stats::default() });
    }

    #[test]
    fn refuses_a_write_to_a_read_only_disk_before_counting_it_or_touching_the_disk() {
        let (block, mut host, mut backend) = setup(Operation::Write, SECTOR);
        write_request(&mut host, REQUEST, [READ_ONLY, 1, SECTOR], &[FIRST]);
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Err(Refusal::ReadOnly));
        assert_eq!(backend.started, vec![]);
        assert_eq!(block.stats(), Stats::default());
        write_request(&mut host, REQUEST, [READ_ONLY, 0, SECTOR], &[FIRST]);
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Ok(Submitted::Done));
        assert_eq!(backend.started[0].device, 1);
    }

    #[test]
    fn answers_no_such_device_for_a_disk_it_does_not_have() {
        let (block, mut host, mut backend) = setup(Operation::Read, SECTOR);
        write_request(&mut host, REQUEST, [2, 0, SECTOR], &[FIRST]);
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Err(Refusal::NoDisk));
        write_request(&mut host, REQUEST, [u64::from(u32::MAX), 0, SECTOR], &[FIRST]);
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Err(Refusal::NoDisk));
        assert_eq!(backend.started, vec![]);
        assert_eq!(block.stats(), Stats::default());
    }

    #[test]
    fn refuses_a_request_past_the_end_before_counting_it() {
        let last_sector = DISK_BYTES / 512;
        for operation in [Operation::Read, Operation::Write, Operation::Discard, Operation::WriteZeroes] {
            let (block, mut host, mut backend) = setup(operation, last_sector - 1);
            assert_eq!(
                block.submit(&mut host, &mut backend, REQUEST),
                Err(Refusal::PastTheEnd),
                "{operation:?}"
            );
            assert_eq!(backend.started, vec![]);
            assert_eq!(block.stats(), Stats::default());
        }
    }

    #[test]
    fn serves_the_last_sectors_of_the_disk() {
        let (block, mut host, mut backend) = setup(Operation::Read, DISK_BYTES / 512 - 2);
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Ok(Submitted::Done));
        assert_eq!(backend.started[0].offset + backend.started[0].bytes, DISK_BYTES);
    }

    #[test]
    fn checks_the_range_of_an_unknown_operation_before_refusing_it() {
        let (block, mut host, mut backend) = setup(Operation::Read, SECTOR);
        write_request(&mut host, REQUEST, [0, 9, SECTOR], &[]);
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Err(Refusal::Unsupported));
        write_request(&mut host, REQUEST, [0, 9, u64::MAX], &[]);
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Err(Refusal::PastTheEnd));
        assert_eq!(backend.started, vec![]);
        assert_eq!(block.stats(), Stats::default());
    }

    #[test]
    fn lets_a_flush_ignore_the_range_and_the_segments() {
        let (block, mut host, mut backend) = setup(Operation::Flush, u64::MAX);
        put_u32(&mut host.memory[at(REQUEST)..], 24, u32::MAX);
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Ok(Submitted::Done));
        assert_eq!(backend.started[0].operation, Operation::Flush);
        assert_eq!(backend.started[0].segments, vec![]);
        assert_eq!(block.stats(), Stats { flushes: 1, ..Stats::default() });
    }

    #[test]
    fn counts_a_discard_even_when_the_disk_cannot_do_it_and_a_write_zeroes_never() {
        let (block, mut host, mut backend) = setup(Operation::Discard, SECTOR);
        backend.answers.extend([Started::Unsupported, Started::Unsupported]);
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Err(Refusal::Unsupported));
        assert_eq!(block.stats(), Stats { discards: 1, ..Stats::default() });
        write_request(&mut host, REQUEST, [0, 4, SECTOR], &[]);
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Err(Refusal::Unsupported));
        assert_eq!(block.stats(), Stats { discards: 1, ..Stats::default() });
    }

    #[test]
    fn counts_a_request_its_disk_failed_and_answers_an_error() {
        let (block, mut host, mut backend) = setup(Operation::Read, SECTOR);
        backend.answers.push_back(Started::Failed);
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Err(Refusal::Failed));
        assert_eq!(block.stats(), Stats { reads: 1, bytes_read: BYTES, ..Stats::default() });
        assert_eq!(block.inflight(), 0);
    }

    #[test]
    fn hands_the_disk_only_the_part_of_a_segment_that_is_in_guest_memory() {
        let edge = u64::try_from(MEMORY_BYTES - 100).unwrap();
        let outside = Segment { address: edge, length: 512 };
        let (block, mut host, mut backend) = setup(Operation::Read, SECTOR);
        write_request(&mut host, REQUEST, [0, 0, SECTOR], &[FIRST, outside]);
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Ok(Submitted::Done));
        assert_eq!(backend.started[0].segments, [FIRST, Segment { address: edge, length: 100 }]);
    }

    #[test]
    fn refuses_a_request_header_outside_guest_memory() {
        let (block, mut host, mut backend) = setup(Operation::Read, SECTOR);
        let edge = u64::try_from(MEMORY_BYTES - 31).unwrap();
        assert!(matches!(block.submit(&mut host, &mut backend, edge), Err(Refusal::Fault(_))));
        assert!(matches!(block.submit(&mut host, &mut backend, u64::MAX), Err(Refusal::Fault(_))));
        assert_eq!(backend.started, vec![]);
    }

    #[test]
    fn refuses_a_segment_list_that_leaves_guest_memory_without_reading_it() {
        let (block, mut host, mut backend) = setup(Operation::Read, SECTOR);
        put_u32(&mut host.memory[at(REQUEST)..], 24, u32::MAX);
        let result = block.submit(&mut host, &mut backend, REQUEST);
        assert!(matches!(result, Err(Refusal::Fault(_))), "{result:?}");
        assert_eq!(backend.started, vec![]);
        assert_eq!(block.stats(), Stats::default());
    }

    fn many_segments(count: usize) -> (FakeHost, Vec<Segment>) {
        let mut host = FakeHost::with_memory(MEMORY_BYTES * 2);
        let segments: Vec<Segment> = (0..count)
            .map(|index| Segment { address: 9000 + u64::try_from(index).unwrap() * 8, length: 8 })
            .collect();
        write_request(&mut host, REQUEST, [0, 0, SECTOR], &segments);
        (host, segments)
    }

    fn roomy_disks() -> FakeDisks {
        FakeDisks { guest_bytes: u64::try_from(MEMORY_BYTES * 2).unwrap(), ..disks() }
    }

    #[test]
    fn passes_on_the_most_segments_the_kernel_sends() {
        let (mut host, segments) = many_segments(MAX_SEGMENTS);
        let mut backend = roomy_disks();
        let block = BlockHost::default();
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Ok(Submitted::Done));
        assert_eq!(backend.started[0].segments, segments);
    }

    #[test]
    fn refuses_more_segments_than_the_kernel_sends_before_counting_or_starting_the_request() {
        for operation in [0, 1] {
            let (mut host, _) = many_segments(MAX_SEGMENTS + 1);
            put_u32(&mut host.memory[at(REQUEST)..], 4, operation);
            let mut backend = roomy_disks();
            let block = BlockHost::default();
            assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Err(Refusal::TooManySegments));
            assert_eq!(backend.started, vec![]);
            assert_eq!(block.stats(), Stats::default());
        }
    }

    #[test]
    fn looks_at_the_segments_of_a_write_before_it_refuses_a_read_only_disk() {
        let (block, mut host, mut backend) = setup(Operation::Write, SECTOR);
        write_request(&mut host, REQUEST, [READ_ONLY, 1, SECTOR], &[FIRST]);
        put_u32(&mut host.memory[at(REQUEST)..], 24, u32::MAX);
        let result = block.submit(&mut host, &mut backend, REQUEST);
        assert!(matches!(result, Err(Refusal::Fault(_))), "{result:?}");
    }

    #[test]
    fn forgets_the_segments_of_the_request_before() {
        let (block, mut host, mut backend) = setup(Operation::Read, SECTOR);
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Ok(Submitted::Done));
        write_request(&mut host, REQUEST, [0, 2, 0], &[]);
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Ok(Submitted::Done));
        assert_eq!(backend.started[1].segments, vec![]);
        write_request(&mut host, REQUEST, [0, 0, 0], &[SECOND]);
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Ok(Submitted::Done));
        assert_eq!(backend.started[2].segments, [SECOND]);
    }

    #[test]
    fn keeps_a_pending_request_in_flight_until_it_completes() {
        let (block, mut host, mut backend) = setup(Operation::Read, SECTOR);
        backend.answers.push_back(Started::Pending);
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Ok(Submitted::Pending));
        assert_eq!(block.inflight(), 1);
        assert_eq!(block.stats().asynchronous, 1);
        assert_eq!(block.reap(), 0);
        assert_eq!(host.raised, 0);
        block.complete(&mut host, REQUEST, false).unwrap();
        assert_eq!(block.inflight(), 0);
        assert_eq!(host.raised, 1);
        assert_eq!(status_of(&host, REQUEST), 0);
        assert_eq!(block.reap(), REQUEST);
        assert_eq!(block.reap(), 0);
    }

    #[test]
    fn writes_an_error_status_into_a_request_whose_disk_failed_later() {
        let (block, mut host, mut backend) = setup(Operation::Read, SECTOR);
        backend.answers.push_back(Started::Pending);
        block.submit(&mut host, &mut backend, REQUEST).unwrap();
        block.complete(&mut host, REQUEST, true).unwrap();
        assert_eq!(status_of(&host, REQUEST), -5);
        assert_eq!(block.reap(), REQUEST);
    }

    #[test]
    fn hands_completed_requests_back_in_the_order_they_completed() {
        let (block, mut host, mut backend) = setup(Operation::Read, SECTOR);
        write_request(&mut host, SECOND_REQUEST, [0, 0, SECTOR], &[FIRST]);
        backend.answers.extend([Started::Pending, Started::Pending]);
        block.submit(&mut host, &mut backend, REQUEST).unwrap();
        block.submit(&mut host, &mut backend, SECOND_REQUEST).unwrap();
        assert_eq!(block.inflight(), 2);
        block.complete(&mut host, SECOND_REQUEST, false).unwrap();
        block.complete(&mut host, REQUEST, false).unwrap();
        assert_eq!(block.completed(), [SECOND_REQUEST, REQUEST]);
        assert_eq!(host.raised, 2);
        assert_eq!((block.reap(), block.reap(), block.reap()), (SECOND_REQUEST, REQUEST, 0));
    }

    #[test]
    fn drops_a_completion_whose_status_cannot_be_written() {
        let mut host = FakeHost::with_memory(MEMORY_BYTES);
        let block = BlockHost::default();
        let edge = u64::try_from(MEMORY_BYTES - 2).unwrap();
        assert!(block.complete(&mut host, edge, false).is_err());
        assert_eq!(block.completed(), Vec::<u64>::new());
        assert_eq!(host.raised, 0);
        assert_eq!(block.inflight(), 0);
    }

    #[derive(Debug, Clone, Default)]
    struct Failure(Rc<Cell<bool>>);

    #[derive(Debug)]
    struct FlakyHost {
        inner: FakeHost,
        failure: Failure,
    }

    impl Host for FlakyHost {
        fn write_guest(&mut self, address: u64, bytes: &[u8]) -> Result<(), GuestFault> {
            self.inner.write_guest(address, bytes)
        }

        fn read_guest(&mut self, address: u64, target: &mut [u8]) -> Result<(), GuestFault> {
            self.inner.read_guest(address, target)
        }

        fn raise(&mut self) {
            self.inner.raise();
        }

        fn import_failed(&mut self) -> bool {
            self.failure.0.get()
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Stage {
        Facts,
        GuestBytes,
        Start,
    }

    #[derive(Debug)]
    struct FlakyDisks {
        inner: FakeDisks,
        failure: Failure,
        fails_at: Stage,
    }

    impl FlakyDisks {
        fn after(&self, stage: Stage) {
            self.failure.0.set(stage == self.fails_at);
        }
    }

    impl Backend for FlakyDisks {
        fn facts(&mut self, device: u32) -> Option<DiskFacts> {
            let facts = self.inner.facts(device);
            self.after(Stage::Facts);
            facts
        }

        fn guest_bytes(&mut self) -> u64 {
            let bytes = self.inner.guest_bytes();
            self.after(Stage::GuestBytes);
            bytes
        }

        fn start(&mut self, job: &Job<'_>) -> Started {
            let started = self.inner.start(job);
            self.after(Stage::Start);
            started
        }
    }

    #[test]
    fn stops_at_the_import_that_failed_and_does_nothing_on_its_fallback() {
        for stage in [Stage::Facts, Stage::GuestBytes, Stage::Start] {
            let (block, host, inner) = setup(Operation::Read, SECTOR);
            let failure = Failure::default();
            let mut host = FlakyHost { inner: host, failure: failure.clone() };
            let mut backend = FlakyDisks { inner, failure, fails_at: stage };
            backend.inner.answers.push_back(Started::Pending);
            assert_eq!(
                block.submit(&mut host, &mut backend, REQUEST),
                Err(Refusal::ImportFailed),
                "{stage:?}"
            );
            assert_eq!(block.inflight(), 0, "{stage:?}");
            let started = usize::from(stage == Stage::Start);
            assert_eq!(backend.inner.started.len(), started, "{stage:?}");
            assert_eq!(block.stats().reads, u64::from(stage == Stage::Start), "{stage:?}");
            assert_eq!(block.stats().asynchronous, 0, "{stage:?}");
        }
    }

    #[test]
    fn reports_no_disk_info_when_the_facts_import_failed() {
        let host = FakeHost::with_memory(MEMORY_BYTES);
        let failure = Failure::default();
        let mut host = FlakyHost { inner: host, failure: failure.clone() };
        let mut backend = FlakyDisks { inner: disks(), failure, fails_at: Stage::Facts };
        assert_eq!(report_info(&mut host, &mut backend, 0, INFO_AT), Err(Refusal::ImportFailed));
        assert!(host.inner.memory.iter().all(|byte| *byte == 0));
    }

    #[test]
    fn holds_no_more_requests_outstanding_than_the_kernels_queues_do() {
        let (block, mut host, mut backend) = setup(Operation::Read, SECTOR);
        backend.answers.extend(std::iter::repeat_n(Started::Pending, MAX_OUTSTANDING + 1));
        for _ in 0..MAX_OUTSTANDING {
            assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Ok(Submitted::Pending));
        }
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Err(Refusal::Busy));
        assert_eq!(block.stats().reads, u64::try_from(MAX_OUTSTANDING).unwrap());
        block.complete(&mut host, REQUEST, false).unwrap();
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Err(Refusal::Busy));
        assert_eq!(block.reap(), REQUEST);
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Ok(Submitted::Pending));
    }

    struct Reentering<'a> {
        block: &'a BlockHost,
        inner: FakeDisks,
        host: FakeHost,
        nested: Option<Result<Submitted, Refusal>>,
    }

    impl Backend for Reentering<'_> {
        fn facts(&mut self, device: u32) -> Option<DiskFacts> {
            self.inner.facts(device)
        }

        fn guest_bytes(&mut self) -> u64 {
            self.inner.guest_bytes()
        }

        fn start(&mut self, job: &Job<'_>) -> Started {
            if self.nested.is_none() {
                let stats_seen = self.block.stats().reads;
                let nested = self.block.submit(&mut self.host, &mut self.inner, SECOND_REQUEST);
                assert_eq!(stats_seen, 1);
                self.nested = Some(nested);
            }
            self.inner.start(job)
        }
    }

    #[test]
    fn lets_a_disk_submit_another_request_while_it_starts_one() {
        let (block, mut host, inner) = setup(Operation::Read, SECTOR);
        write_request(&mut host, SECOND_REQUEST, [0, 1, SECTOR], &[SECOND]);
        let mut backend = Reentering { block: &block, inner, host: host.clone(), nested: None };
        backend.inner.answers.extend([Started::Done, Started::Pending]);
        assert_eq!(block.submit(&mut host, &mut backend, REQUEST), Ok(Submitted::Pending));
        assert_eq!(backend.nested, Some(Ok(Submitted::Done)));
        assert_eq!(block.inflight(), 1);
        let order: Vec<_> = backend.inner.started.iter().map(|job| (job.request, job.operation)).collect();
        assert_eq!(order, [(SECOND_REQUEST, Operation::Write), (REQUEST, Operation::Read)]);
        let expected = Stats {
            reads: 1,
            writes: 1,
            bytes_read: BYTES,
            bytes_written: BYTES,
            asynchronous: 1,
            ..Stats::default()
        };
        assert_eq!(block.stats(), expected);
    }
}
