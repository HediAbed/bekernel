use device_kit::{GuestFault, Host};

use crate::refusal::Refusal;
use crate::wire::{u32_at, u64_at};

pub const SECTOR_BYTES: u64 = 512;
pub const STATUS_AT: u64 = 28;
pub const MAX_SEGMENTS: usize = 128;
const HEADER_BYTES: usize = 32;
const OPERATION_AT: usize = 4;
const SECTOR_AT: usize = 8;
const BYTES_AT: usize = 16;
const SEGMENT_COUNT_AT: usize = 24;
const SEGMENT_LIST_AT: u64 = 32;
const ADDRESS_BYTES: usize = size_of::<u64>();
const SEGMENT_BYTES: usize = 2 * ADDRESS_BYTES;
const LIST_BYTES: usize = MAX_SEGMENTS * SEGMENT_BYTES;
const SEGMENT_BYTES_WIDE: u64 = SEGMENT_BYTES as u64;
const MAX_SEGMENTS_WIDE: u64 = MAX_SEGMENTS as u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Operation {
    Read = 0,
    Write = 1,
    Flush = 2,
    Discard = 3,
    WriteZeroes = 4,
}

impl Operation {
    const ALL: [Self; 5] = [Self::Read, Self::Write, Self::Flush, Self::Discard, Self::WriteZeroes];

    #[must_use]
    pub const fn code(self) -> u32 {
        self as u32
    }

    #[must_use]
    pub fn from_code(code: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|operation| operation.code() == code)
    }

    pub(crate) const fn moves_data(self) -> bool {
        matches!(self, Self::Read | Self::Write)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct Segment {
    pub address: u64,
    pub length: u64,
}

impl Segment {
    fn decode(bytes: &[u8; SEGMENT_BYTES]) -> Self {
        Self { address: u64_at(bytes, 0), length: u64_at(bytes, ADDRESS_BYTES) }
    }

    fn clipped(self, guest_bytes: u64) -> Self {
        let start = self.address.min(guest_bytes);
        let end = self.address.saturating_add(self.length).min(guest_bytes);
        Self { address: start, length: end - start }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub device: u32,
    pub operation: u32,
    pub sector: u64,
    pub bytes: u64,
    pub segment_count: u32,
}

impl Header {
    pub fn read(host: &mut impl Host, request: u64) -> Result<Self, GuestFault> {
        let mut raw = [0; HEADER_BYTES];
        host.read_guest(request, &mut raw)?;
        Ok(Self {
            device: u32_at(&raw, 0),
            operation: u32_at(&raw, OPERATION_AT),
            sector: u64_at(&raw, SECTOR_AT),
            bytes: u64_at(&raw, BYTES_AT),
            segment_count: u32_at(&raw, SEGMENT_COUNT_AT),
        })
    }

    pub fn offset_within(&self, size: u64, operation: Option<Operation>) -> Result<u64, Refusal> {
        let offset = self.sector.saturating_mul(SECTOR_BYTES);
        if operation == Some(Operation::Flush) {
            return Ok(offset);
        }
        let end = self.sector.checked_mul(SECTOR_BYTES).and_then(|start| start.checked_add(self.bytes));
        match end {
            Some(end) if end <= size => Ok(offset),
            _ => Err(Refusal::PastTheEnd),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SegmentList {
    at: u64,
    count: u32,
}

impl SegmentList {
    pub fn locate(request: u64, count: u32, guest_bytes: u64) -> Result<Self, Refusal> {
        let at = request.saturating_add(SEGMENT_LIST_AT);
        let bytes = u64::from(count) * SEGMENT_BYTES_WIDE;
        let inside = at.checked_add(bytes).is_some_and(|end| end <= guest_bytes);
        if !inside {
            let length = usize::try_from(bytes).unwrap_or(usize::MAX);
            return Err(GuestFault { address: at, length }.into());
        }
        if u64::from(count) > MAX_SEGMENTS_WIDE {
            return Err(Refusal::TooManySegments);
        }
        Ok(Self { at, count })
    }

    pub fn read(self, host: &mut impl Host, guest_bytes: u64) -> Result<Vec<Segment>, Refusal> {
        let count = usize::try_from(self.count).unwrap_or(MAX_SEGMENTS);
        let mut raw = [0; LIST_BYTES];
        let raw = &mut raw[..count * SEGMENT_BYTES];
        host.read_guest(self.at, raw)?;
        let mut segments = Vec::new();
        segments.try_reserve_exact(count).map_err(|_| Refusal::OutOfMemory)?;
        let (chunks, _) = raw.as_chunks::<SEGMENT_BYTES>();
        segments.extend(chunks.iter().map(|chunk| Segment::decode(chunk).clipped(guest_bytes)));
        Ok(segments)
    }
}

#[cfg(test)]
mod tests {
    use device_kit::fake::FakeHost;

    use super::*;
    use crate::wire::{put_u32, put_u64};

    const MEMORY_BYTES: usize = 8192;
    const GUEST_BYTES: u64 = MEMORY_BYTES as u64;
    const REQUEST: u64 = 64;
    const DISK_BYTES: u64 = 1 << 20;
    const DEVICE: u32 = 3;
    const SECTOR: u64 = 9;
    const BYTES: u64 = 1024;
    const FIRST: Segment = Segment { address: 1024, length: 512 };
    const SECOND: Segment = Segment { address: 2048, length: 512 };

    fn host_with_segments(at: u64, segments: &[Segment]) -> FakeHost {
        let mut host = FakeHost::with_memory(MEMORY_BYTES);
        let memory = &mut host.memory[usize::try_from(at).unwrap()..];
        for (index, segment) in segments.iter().enumerate() {
            put_u64(memory, index * SEGMENT_BYTES, segment.address);
            put_u64(memory, index * SEGMENT_BYTES + ADDRESS_BYTES, segment.length);
        }
        host
    }

    fn header(sector: u64, bytes: u64) -> Header {
        Header { device: 0, operation: Operation::Read.code(), sector, bytes, segment_count: 0 }
    }

    #[test]
    fn decodes_the_header_the_kernel_lays_out() {
        let mut host = FakeHost::with_memory(MEMORY_BYTES);
        let memory = &mut host.memory[usize::try_from(REQUEST).unwrap()..];
        put_u32(memory, 0, DEVICE);
        put_u32(memory, OPERATION_AT, Operation::Write.code());
        put_u64(memory, SECTOR_AT, SECTOR);
        put_u64(memory, BYTES_AT, BYTES);
        put_u32(memory, SEGMENT_COUNT_AT, 2);
        let expected = Header {
            device: DEVICE,
            operation: Operation::Write.code(),
            sector: SECTOR,
            bytes: BYTES,
            segment_count: 2,
        };
        assert_eq!(Header::read(&mut host, REQUEST), Ok(expected));
    }

    #[test]
    fn faults_on_a_header_that_leaves_guest_memory() {
        let mut host = FakeHost::with_memory(MEMORY_BYTES);
        assert!(Header::read(&mut host, GUEST_BYTES - 31).is_err());
        assert!(Header::read(&mut host, u64::MAX).is_err());
        assert!(Header::read(&mut host, GUEST_BYTES - 32).is_ok());
    }

    #[test]
    fn names_the_operations_by_the_kernels_numbers() {
        for (code, operation) in Operation::ALL.into_iter().enumerate() {
            let code = u32::try_from(code).unwrap();
            assert_eq!(Operation::from_code(code), Some(operation));
            assert_eq!(operation.code(), code);
        }
        assert_eq!(Operation::from_code(5), None);
        assert_eq!(Operation::from_code(u32::MAX), None);
    }

    #[test]
    fn moves_data_only_for_reads_and_writes() {
        let moving: Vec<_> = Operation::ALL.into_iter().filter(|operation| operation.moves_data()).collect();
        assert_eq!(moving, [Operation::Read, Operation::Write]);
    }

    #[test]
    fn ends_a_request_exactly_at_the_end_of_the_disk() {
        let last_sector = DISK_BYTES / SECTOR_BYTES - 1;
        let read = Some(Operation::Read);
        let last = header(last_sector, SECTOR_BYTES);
        assert_eq!(last.offset_within(DISK_BYTES, read), Ok(DISK_BYTES - SECTOR_BYTES));
        let past = header(last_sector, SECTOR_BYTES + 1);
        assert_eq!(past.offset_within(DISK_BYTES, read), Err(Refusal::PastTheEnd));
        assert_eq!(header(0, 0).offset_within(0, read), Ok(0));
    }

    #[test]
    fn refuses_a_range_that_overflows_instead_of_wrapping_into_the_disk() {
        let read = Some(Operation::Read);
        assert_eq!(header(u64::MAX, 0).offset_within(DISK_BYTES, read), Err(Refusal::PastTheEnd));
        assert_eq!(header(1, u64::MAX).offset_within(DISK_BYTES, read), Err(Refusal::PastTheEnd));
        assert_eq!(header(0, u64::MAX).offset_within(DISK_BYTES, None), Err(Refusal::PastTheEnd));
    }

    #[test]
    fn lets_a_flush_name_any_range() {
        let flush = Some(Operation::Flush);
        assert_eq!(header(u64::MAX, u64::MAX).offset_within(0, flush), Ok(u64::MAX));
    }

    #[test]
    fn refuses_a_segment_list_that_leaves_guest_memory_or_is_longer_than_the_kernel_sends() {
        let ample = GUEST_BYTES * 64;
        let limit = u32::try_from(MAX_SEGMENTS).unwrap();
        assert!(SegmentList::locate(REQUEST, 0, GUEST_BYTES).is_ok());
        assert!(SegmentList::locate(REQUEST, limit, ample).is_ok());
        assert_eq!(SegmentList::locate(REQUEST, limit + 1, ample), Err(Refusal::TooManySegments));
        let last_fit = 3;
        let near_end = GUEST_BYTES - SEGMENT_LIST_AT - u64::from(last_fit) * SEGMENT_BYTES_WIDE;
        assert!(SegmentList::locate(near_end, last_fit, GUEST_BYTES).is_ok());
        assert!(matches!(SegmentList::locate(near_end, last_fit + 1, GUEST_BYTES), Err(Refusal::Fault(_))));
        assert!(matches!(SegmentList::locate(REQUEST, u32::MAX, GUEST_BYTES), Err(Refusal::Fault(_))));
        assert!(matches!(SegmentList::locate(u64::MAX, 1, u64::MAX), Err(Refusal::Fault(_))));
    }

    fn read_list(host: &mut FakeHost, at: u64, count: u32) -> Result<Vec<Segment>, Refusal> {
        SegmentList::locate(at - SEGMENT_LIST_AT, count, GUEST_BYTES)?.read(host, GUEST_BYTES)
    }

    #[test]
    fn reads_every_segment_in_order() {
        let mut host = host_with_segments(SEGMENT_LIST_AT, &[FIRST, SECOND]);
        assert_eq!(read_list(&mut host, SEGMENT_LIST_AT, 2), Ok(vec![FIRST, SECOND]));
        assert_eq!(read_list(&mut host, SEGMENT_LIST_AT, 0), Ok(vec![]));
    }

    #[test]
    fn clips_a_segment_to_guest_memory_as_a_subarray_does() {
        let cases = [
            (Segment { address: GUEST_BYTES, length: 1 }, Segment { address: GUEST_BYTES, length: 0 }),
            (
                Segment { address: GUEST_BYTES - 1, length: 2 },
                Segment { address: GUEST_BYTES - 1, length: 1 },
            ),
            (Segment { address: u64::MAX, length: 2 }, Segment { address: GUEST_BYTES, length: 0 }),
            (Segment { address: 1, length: u64::MAX }, Segment { address: 1, length: GUEST_BYTES - 1 }),
            (Segment { address: 8, length: 0 }, Segment { address: 8, length: 0 }),
            (FIRST, FIRST),
        ];
        for (asked, clipped) in cases {
            let mut host = host_with_segments(SEGMENT_LIST_AT, &[asked]);
            assert_eq!(read_list(&mut host, SEGMENT_LIST_AT, 1), Ok(vec![clipped]), "{asked:?}");
        }
    }

    #[test]
    fn keeps_a_segment_that_ends_exactly_at_the_end_of_guest_memory() {
        let last = Segment { address: GUEST_BYTES - SECTOR_BYTES, length: SECTOR_BYTES };
        let mut host = host_with_segments(SEGMENT_LIST_AT, &[last]);
        assert_eq!(read_list(&mut host, SEGMENT_LIST_AT, 1), Ok(vec![last]));
    }

    #[test]
    fn reads_a_list_of_the_most_segments_it_accepts() {
        let list: Vec<Segment> = (0..MAX_SEGMENTS)
            .map(|index| Segment { address: 4096, length: u64::try_from(index).unwrap() })
            .collect();
        let mut host = host_with_segments(SEGMENT_LIST_AT, &list);
        assert_eq!(read_list(&mut host, SEGMENT_LIST_AT, u32::try_from(MAX_SEGMENTS).unwrap()), Ok(list));
    }
}
