use crate::error::GpuError;
use crate::wire::{BACKING_ENTRY_BYTES, BACKING_HEADER_BYTES, Fields};

const ADDRESS_AT: usize = 0;
const LENGTH_AT: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub address: u64,
    pub length: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    pub address: u64,
    pub destination: u64,
    pub length: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Backing {
    entries: Vec<Entry>,
    starts: Vec<u64>,
}

fn room_for<T>(count: usize) -> Result<Vec<T>, GpuError> {
    let mut items = Vec::new();
    items.try_reserve_exact(count).map_err(|_| GpuError::OutOfMemory)?;
    Ok(items)
}

impl Backing {
    pub fn parse(request: &[u8], count: u32, memory_size: u64, budget: usize) -> Result<Self, GpuError> {
        let held = usize::try_from(count).map_err(|_| GpuError::OutOfMemory)?;
        if held > budget {
            return Err(GpuError::OutOfMemory);
        }
        let needed = u64::from(count) * BACKING_ENTRY_BYTES + BACKING_HEADER_BYTES as u64;
        let fields = Fields::require(request, needed)?;
        let mut backing = Self { entries: room_for(held)?, starts: room_for(held)? };
        let mut start = 0_u64;
        for index in 0..u64::from(count) {
            let at =
                BACKING_HEADER_BYTES + usize::try_from(index * BACKING_ENTRY_BYTES).unwrap_or(usize::MAX);
            let entry =
                Entry { address: fields.u64_at(at + ADDRESS_AT), length: fields.u32_at(at + LENGTH_AT) };
            let end = entry.address.checked_add(u64::from(entry.length));
            if end.is_none_or(|end| end > memory_size) {
                return Err(GpuError::InvalidParameter);
            }
            backing.entries.push(entry);
            backing.starts.push(start);
            start += u64::from(entry.length);
        }
        Ok(backing)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn gather<E>(
        &self,
        offset: u64,
        length: u64,
        destination: u64,
        mut take: impl FnMut(Segment) -> Result<(), E>,
    ) -> Result<u64, E> {
        let first = self.starts.partition_point(|start| *start <= offset).saturating_sub(1);
        let (mut offset, mut remaining, mut destination) = (offset, length, destination);
        let mut gathered = 0;
        for (entry, start) in self.entries.iter().zip(&self.starts).skip(first) {
            if remaining == 0 {
                break;
            }
            let skip = offset.saturating_sub(*start);
            let held = u64::from(entry.length);
            if skip >= held {
                continue;
            }
            let taken = remaining.min(held - skip);
            take(Segment { address: entry.address + skip, destination, length: taken })?;
            destination += taken;
            offset += taken;
            remaining -= taken;
            gathered += taken;
        }
        Ok(gathered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{HEADER_BYTES, put_u32};

    const MEMORY: u64 = 1 << 20;
    const BUDGET: usize = 64;

    fn attach(entries: &[(u64, u32)]) -> Vec<u8> {
        let mut bytes = vec![0; BACKING_HEADER_BYTES];
        put_u32(&mut bytes, HEADER_BYTES + 4, u32::try_from(entries.len()).unwrap());
        for (address, length) in entries {
            bytes.extend_from_slice(&address.to_le_bytes());
            bytes.extend_from_slice(&length.to_le_bytes());
            bytes.extend_from_slice(&[0; 4]);
        }
        bytes
    }

    fn backing(entries: &[(u64, u32)]) -> Backing {
        Backing::parse(&attach(entries), u32::try_from(entries.len()).unwrap(), MEMORY, BUDGET).unwrap()
    }

    fn gathered(backing: &Backing, offset: u64, length: u64, destination: u64) -> Vec<(u64, u64, u64)> {
        let mut found = Vec::new();
        let gathered = backing
            .gather(offset, length, destination, |s| {
                found.push((s.address, s.destination, s.length));
                Ok::<(), ()>(())
            })
            .unwrap();
        assert_eq!(gathered, found.iter().map(|(_, _, taken)| taken).sum::<u64>());
        found
    }

    #[test]
    fn walks_the_entries_a_range_crosses() {
        let scattered = backing(&[(100, 10), (500, 4), (900, 20)]);
        assert_eq!(gathered(&scattered, 8, 10, 0), vec![(108, 0, 2), (500, 2, 4), (900, 6, 4)]);
    }

    #[test]
    fn starts_inside_an_entry_and_stops_when_the_range_is_served() {
        let scattered = backing(&[(100, 10), (500, 10)]);
        assert_eq!(gathered(&scattered, 12, 3, 40), vec![(502, 40, 3)]);
    }

    #[test]
    fn serves_only_what_the_backing_holds() {
        let scattered = backing(&[(100, 4)]);
        assert_eq!(gathered(&scattered, 2, 10, 0), vec![(102, 0, 2)]);
        assert_eq!(gathered(&scattered, 4, 10, 0), Vec::new());
        assert_eq!(gathered(&scattered, u64::MAX, 10, 0), Vec::new());
    }

    #[test]
    fn skips_empty_entries() {
        let scattered = backing(&[(0, 0), (100, 4), (0, 0), (200, 4)]);
        assert_eq!(gathered(&scattered, 2, 4, 0), vec![(102, 0, 2), (200, 2, 2)]);
        assert_eq!(gathered(&backing(&[(0, 0), (0, 0)]), 0, 4, 0), Vec::new());
    }

    #[test]
    fn refuses_entries_outside_the_guest_memory() {
        assert_eq!(
            Backing::parse(&attach(&[(MEMORY - 4, 5)]), 1, MEMORY, BUDGET),
            Err(GpuError::InvalidParameter)
        );
        assert_eq!(
            Backing::parse(&attach(&[(u64::MAX, 2)]), 1, MEMORY, BUDGET),
            Err(GpuError::InvalidParameter)
        );
        assert!(Backing::parse(&attach(&[(MEMORY - 4, 4)]), 1, MEMORY, BUDGET).is_ok());
    }

    #[test]
    fn refuses_a_count_the_request_cannot_hold() {
        let request = attach(&[(0, 4)]);
        assert_eq!(Backing::parse(&request, 2, MEMORY, BUDGET), Err(GpuError::InvalidParameter));
        assert_eq!(Backing::parse(&request, 3, MEMORY, BUDGET), Err(GpuError::InvalidParameter));
    }

    #[test]
    fn refuses_a_count_above_the_budget_before_looking_at_the_request() {
        let request = attach(&[(0, 4)]);
        assert_eq!(Backing::parse(&request, u32::MAX, MEMORY, BUDGET), Err(GpuError::OutOfMemory));
        assert_eq!(Backing::parse(&request, 2, MEMORY, 1), Err(GpuError::OutOfMemory));
        assert!(Backing::parse(&request, 1, MEMORY, 1).is_ok());
    }

    #[test]
    fn a_failing_take_ends_the_gather_with_its_error() {
        let scattered = backing(&[(100, 4), (200, 4)]);
        let mut seen = 0;
        let outcome = scattered.gather(0, 8, 0, |_| {
            seen += 1;
            Err("stop")
        });
        assert_eq!((outcome, seen), (Err("stop"), 1));
    }
}
