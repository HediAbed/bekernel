use device_block::{
    Backend, BlockHost, DiskFacts, FLAG_FLUSH, Job, Operation, Segment, Started, report_info,
};

use crate::abi::GuestMemory;
use crate::disk::FileDisk;
use crate::link::DeviceLink;

const INFO_WRITTEN: i32 = 0;

#[derive(Debug)]
struct Disks {
    files: Vec<FileDisk>,
    guest: GuestMemory,
}

fn transfer(disk: &FileDisk, guest: &GuestMemory, job: &Job<'_>) -> bool {
    let mut position = job.offset;
    for Segment { address, length } in job.segments {
        let Ok(length) = usize::try_from(*length) else { return false };
        let mut at = position;
        let done = match job.operation {
            Operation::Read => guest.write_chunks(*address, length, |target| {
                let result = disk.read(at, target);
                at += target.len() as u64;
                result
            }),
            _ => guest.read_chunks(*address, length, |bytes| {
                let result = disk.write(at, bytes);
                at += bytes.len() as u64;
                result
            }),
        };
        if !matches!(done, Ok(Ok(()))) {
            return false;
        }
        position += length as u64;
    }
    true
}

impl Backend for Disks {
    fn facts(&mut self, device: u32) -> Option<DiskFacts> {
        let disk = self.files.get(usize::try_from(device).ok()?)?;
        Some(DiskFacts {
            size: disk.size(),
            flags: FLAG_FLUSH,
            read_only: disk.read_only(),
            block_size: None,
        })
    }

    fn guest_bytes(&mut self) -> u64 {
        self.guest.len() as u64
    }

    fn start(&mut self, job: &Job<'_>) -> Started {
        let Some(disk) = usize::try_from(job.device).ok().and_then(|index| self.files.get(index)) else {
            return Started::Failed;
        };
        let succeeded = match job.operation {
            Operation::Read | Operation::Write => transfer(disk, &self.guest, job),
            Operation::Flush => disk.flush().is_ok(),
            Operation::Discard | Operation::WriteZeroes => return Started::Unsupported,
        };
        if succeeded { Started::Done } else { Started::Failed }
    }
}

#[derive(Debug)]
pub struct BlockDevices {
    host: BlockHost,
    disks: Disks,
    link: DeviceLink,
}

impl BlockDevices {
    #[must_use]
    pub fn new(link: DeviceLink, files: Vec<FileDisk>) -> Self {
        let guest = link.guest().clone();
        Self { host: BlockHost::default(), disks: Disks { files, guest }, link }
    }

    pub fn info(&mut self, device: u32, address: u64) -> i32 {
        match report_info(&mut self.link, &mut self.disks, device, address) {
            Ok(()) => INFO_WRITTEN,
            Err(refusal) => refusal.status(),
        }
    }

    pub fn submit(&mut self, request: u64) -> i32 {
        match self.host.submit(&mut self.link, &mut self.disks, request) {
            Ok(submitted) => submitted.status(),
            Err(refusal) => refusal.status(),
        }
    }

    pub fn reap(&mut self) -> u64 {
        self.host.reap()
    }

    pub fn flush_all(&self) -> std::io::Result<()> {
        self.disks.files.iter().filter(|disk| !disk.read_only()).try_for_each(crate::disk::FileDisk::flush)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use wasmtime::{Engine, Memory, MemoryType, Store};

    use super::*;

    const PAGES: u32 = 8;
    const SOURCE_AT: u64 = 4096;
    const TARGET_AT: u64 = 4096 + 200_000;
    const LENGTH: u64 = 150_000;
    const DISK_BYTES: u64 = 1 << 20;

    struct Rig {
        _store: Store<()>,
        disks: Disks,
        path: std::path::PathBuf,
        _directory: tempfile::TempDir,
    }

    fn rig(read_only: bool) -> Rig {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("disk.img");
        fs::write(&path, vec![0_u8; usize::try_from(DISK_BYTES).unwrap()]).unwrap();
        let mut store = Store::new(&Engine::default(), ());
        let memory = Memory::new(&mut store, MemoryType::new(PAGES, Some(PAGES)).unwrap()).unwrap();
        let guest = GuestMemory::of_memory(memory, &store).unwrap();
        let files = vec![FileDisk::open(&path, read_only).unwrap()];
        Rig { _store: store, disks: Disks { files, guest }, path, _directory: directory }
    }

    fn job(operation: Operation, device: u32, offset: u64, segments: &[Segment]) -> Job<'_> {
        Job {
            device,
            operation,
            request: 0,
            offset,
            bytes: segments.iter().map(|part| part.length).sum(),
            segments,
        }
    }

    #[test]
    fn a_write_larger_than_one_chunk_reaches_the_file_and_reads_back_into_other_guest_memory() {
        let mut rig = rig(false);
        let pattern: Vec<u8> = (0..LENGTH).map(|index| u8::try_from(index % 251).unwrap()).collect();
        rig.disks.guest.write(SOURCE_AT, &pattern).unwrap();
        let write = [Segment { address: SOURCE_AT, length: LENGTH }];
        assert_eq!(rig.disks.start(&job(Operation::Write, 0, 512, &write)), Started::Done);
        assert_eq!(rig.disks.start(&job(Operation::Flush, 0, 0, &[])), Started::Done);
        assert_eq!(&fs::read(&rig.path).unwrap()[512..512 + pattern.len()], pattern.as_slice());
        let read = [Segment { address: TARGET_AT, length: LENGTH }];
        assert_eq!(rig.disks.start(&job(Operation::Read, 0, 512, &read)), Started::Done);
        let mut back = vec![0; pattern.len()];
        rig.disks.guest.read(TARGET_AT, &mut back).unwrap();
        assert_eq!(back, pattern);
    }

    #[test]
    fn a_segment_split_in_two_is_written_back_to_back() {
        let mut rig = rig(false);
        rig.disks.guest.write(SOURCE_AT, &[1, 2, 3, 4]).unwrap();
        rig.disks.guest.write(SOURCE_AT + 100, &[5, 6]).unwrap();
        let segments =
            [Segment { address: SOURCE_AT, length: 4 }, Segment { address: SOURCE_AT + 100, length: 2 }];
        assert_eq!(rig.disks.start(&job(Operation::Write, 0, 0, &segments)), Started::Done);
        assert_eq!(&fs::read(&rig.path).unwrap()[..6], [1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn writes_to_a_read_only_disk_unknown_disks_and_guest_addresses_outside_memory_fail() {
        let mut rig = rig(true);
        let segment = [Segment { address: SOURCE_AT, length: 16 }];
        assert_eq!(rig.disks.start(&job(Operation::Write, 0, 0, &segment)), Started::Failed);
        assert_eq!(rig.disks.start(&job(Operation::Read, 7, 0, &segment)), Started::Failed);
        let outside = [Segment { address: u64::from(PAGES) * 65536, length: 16 }];
        assert_eq!(rig.disks.start(&job(Operation::Read, 0, 0, &outside)), Started::Failed);
        assert_eq!(rig.disks.start(&job(Operation::Discard, 0, 0, &[])), Started::Unsupported);
    }

    #[test]
    fn flushing_every_writable_disk_succeeds_and_skips_read_only_ones() {
        let rig = rig(true);
        let devices = BlockDevices {
            host: BlockHost::default(),
            disks: rig.disks,
            link: crate::link::DeviceLink::new(
                GuestMemory::empty(),
                std::sync::Arc::new(crate::interrupts::Interrupts::default()),
                None,
            ),
        };
        assert!(devices.flush_all().is_ok());
    }
}
