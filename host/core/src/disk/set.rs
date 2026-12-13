use std::cell::RefCell;
use std::rc::Rc;

use device_block::{
    DiskFacts, FLAG_DISCARD, FLAG_FLUSH, FLAG_READ_ONLY, FLAG_WRITE_ZEROES, MAX_DEVICES, Operation,
};

use super::error::DiskError;
use super::http::HttpDisk;
use super::memory::MemoryDisk;
use super::opfs::OpfsDisk;
use super::segment::Segment;

const WRITABLE_FLAGS: u32 = FLAG_FLUSH | FLAG_DISCARD | FLAG_WRITE_ZEROES;

#[derive(Debug, Clone)]
pub struct Call {
    pub operation: Operation,
    pub offset: u64,
    pub bytes: u64,
    pub segments: Vec<Segment>,
}

#[derive(Debug)]
pub enum Disk {
    Memory(MemoryDisk),
    Opfs(OpfsDisk),
    Http(HttpDisk),
}

impl Disk {
    #[must_use]
    pub fn facts(&self) -> DiskFacts {
        let (size, flags, read_only) = match self {
            Self::Memory(disk) => (disk.size(), WRITABLE_FLAGS, false),
            Self::Opfs(disk) => (disk.size(), WRITABLE_FLAGS, false),
            Self::Http(disk) => (disk.size(), FLAG_READ_ONLY, true),
        };
        DiskFacts { size, flags, read_only, block_size: None }
    }

    #[must_use]
    pub const fn supports(&self, operation: Operation) -> bool {
        !matches!((self, operation), (Self::Http(_), Operation::Discard | Operation::WriteZeroes))
    }

    pub async fn perform(&self, call: &Call) -> Result<(), DiskError> {
        match self {
            Self::Memory(disk) => {
                match call.operation {
                    Operation::Read => disk.read(call.offset, &call.segments),
                    Operation::Write => disk.write(call.offset, &call.segments),
                    Operation::Discard | Operation::WriteZeroes => disk.write_zeroes(call.offset, call.bytes),
                    Operation::Flush => {}
                }
                Ok(())
            }
            Self::Opfs(disk) => match call.operation {
                Operation::Read => disk.read(call.offset, &call.segments).await,
                Operation::Write => disk.write(call.offset, &call.segments).await,
                Operation::Flush => disk.flush().await,
                Operation::Discard | Operation::WriteZeroes => {
                    disk.write_zeroes(call.offset, call.bytes).await
                }
            },
            Self::Http(disk) => match call.operation {
                Operation::Read => disk.read(call.offset, &call.segments).await,
                Operation::Flush => Ok(()),
                Operation::Write | Operation::Discard | Operation::WriteZeroes => Err(DiskError::ReadOnly),
            },
        }
    }

    #[must_use]
    pub fn persistent(&self) -> Option<&OpfsDisk> {
        match self {
            Self::Opfs(disk) if disk.is_persistent() => Some(disk),
            _ => None,
        }
    }

    pub fn close(&self) {
        if let Self::Opfs(disk) = self {
            disk.close();
        }
    }
}

#[derive(Debug, Default)]
pub struct DiskSet {
    slots: RefCell<Vec<Option<Rc<Disk>>>>,
}

impl DiskSet {
    pub fn reserve(&self) -> Option<usize> {
        let mut slots = self.slots.borrow_mut();
        if slots.len() >= MAX_DEVICES {
            return None;
        }
        slots.push(None);
        Some(slots.len() - 1)
    }

    pub fn fill(&self, index: usize, disk: Disk) {
        if let Some(slot) = self.slots.borrow_mut().get_mut(index) {
            *slot = Some(Rc::new(disk));
        }
    }

    #[must_use]
    pub fn get(&self, device: u32) -> Option<Rc<Disk>> {
        let index = usize::try_from(device).ok()?;
        self.slots.borrow().get(index).cloned().flatten()
    }

    #[must_use]
    pub fn all(&self) -> Vec<Rc<Disk>> {
        self.slots.borrow().iter().flatten().cloned().collect()
    }
}
