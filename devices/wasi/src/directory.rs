use device_kit::Host;

use crate::descriptors::{Descriptor, MAX_OPEN_FILES, ROOT_NAME};
use crate::error::WasiError;
use crate::memory::{self, U32_BYTES, put, slice_of};
use crate::platform::{Checked, Platform};
use crate::wasi::Wasi;

pub const MAX_PATH_BYTES: u64 = 4096;

const OFLAGS_CREATE: u32 = 1;
const OFLAGS_DIRECTORY: u32 = 2;
const OFLAGS_TRUNCATE: u32 = 8;

const FILESTAT_BYTES: usize = 64;
const FILESTAT_TYPE_OFFSET: usize = 16;
const FILESTAT_LINKS_OFFSET: usize = 24;
const FILESTAT_SIZE_OFFSET: usize = 32;
const SINGLE_LINK: u64 = 1;

const PRESTAT_BYTES: usize = U32_BYTES + U32_BYTES;
const PRESTAT_DIRECTORY_TAG: u32 = 0;
const PRESTAT_NAME_LENGTH_OFFSET: usize = U32_BYTES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum FileType {
    CharacterDevice = 2,
    Directory = 3,
    RegularFile = 4,
}

impl FileType {
    fn of(descriptor: Descriptor) -> Self {
        match descriptor {
            Descriptor::File(_) => Self::RegularFile,
            Descriptor::Root => Self::Directory,
            Descriptor::Stdin | Descriptor::Stdout | Descriptor::Stderr => Self::CharacterDevice,
        }
    }
}

fn filestat(descriptor: Descriptor) -> [u8; FILESTAT_BYTES] {
    let mut record = [0; FILESTAT_BYTES];
    record[FILESTAT_TYPE_OFFSET] = FileType::of(descriptor) as u8;
    put(&mut record, FILESTAT_LINKS_OFFSET, &SINGLE_LINK.to_le_bytes());
    if let Descriptor::File(file) = descriptor {
        put(&mut record, FILESTAT_SIZE_OFFSET, &file.length.to_le_bytes());
    }
    record
}

fn prestat() -> [u8; PRESTAT_BYTES] {
    let mut record = [0; PRESTAT_BYTES];
    put(&mut record, 0, &PRESTAT_DIRECTORY_TAG.to_le_bytes());
    let name_length = u32::try_from(ROOT_NAME.len()).unwrap_or(u32::MAX);
    put(&mut record, PRESTAT_NAME_LENGTH_OFFSET, &name_length.to_le_bytes());
    record
}

impl Wasi {
    pub fn fd_close(&self, descriptor: u32) -> Result<(), WasiError> {
        match self.descriptor(descriptor) {
            Some(Descriptor::File(_)) => {
                self.descriptors.borrow_mut().close(descriptor);
                Ok(())
            }
            _ => Err(WasiError::BadDescriptor),
        }
    }

    pub fn fd_filestat_get(&self, host: &mut impl Host, descriptor: u32, at: u32) -> Result<(), WasiError> {
        let found = self.descriptor(descriptor).ok_or(WasiError::BadDescriptor)?;
        Ok(host.write_guest(u64::from(at), &filestat(found))?)
    }

    pub fn fd_prestat_get(&self, host: &mut impl Host, descriptor: u32, at: u32) -> Result<(), WasiError> {
        match self.descriptor(descriptor) {
            Some(Descriptor::Root) => Ok(host.write_guest(u64::from(at), &prestat())?),
            _ => Err(WasiError::BadDescriptor),
        }
    }

    pub fn fd_prestat_dir_name(
        &self,
        host: &mut impl Host,
        descriptor: u32,
        at: u32,
        length: u32,
    ) -> Result<(), WasiError> {
        match self.descriptor(descriptor) {
            Some(Descriptor::Root) => {
                let (_, name_length) =
                    slice_of(0, length, u64::try_from(ROOT_NAME.len()).unwrap_or(u64::MAX));
                let name = &ROOT_NAME[..usize::try_from(name_length).unwrap_or(ROOT_NAME.len())];
                Ok(host.write_guest(u64::from(at), name)?)
            }
            _ => Err(WasiError::BadDescriptor),
        }
    }

    pub fn path_open(
        &self,
        host: &mut impl Platform,
        directory: u32,
        path: u32,
        path_length: u32,
        oflags: u32,
        opened_at: u32,
    ) -> Result<(), WasiError> {
        match self.descriptor(directory) {
            None => return Err(WasiError::BadDescriptor),
            Some(Descriptor::Root) => {}
            Some(_) => return Err(WasiError::NotDirectory),
        }
        if oflags & (OFLAGS_CREATE | OFLAGS_TRUNCATE) != 0 {
            return Err(WasiError::ReadOnly);
        }
        let name = read_path(host, path, path_length)?;
        let file = self.catalog.lookup(&name).ok_or(WasiError::NoEntry)?;
        if oflags & OFLAGS_DIRECTORY != 0 {
            return Err(WasiError::NotDirectory);
        }
        let number = self.free_descriptor()?;
        host.write_guest(u64::from(opened_at), &number.to_le_bytes())?;
        self.descriptors.borrow_mut().insert_file(number, file);
        Ok(())
    }

    fn free_descriptor(&self) -> Result<u32, WasiError> {
        let descriptors = self.descriptors.borrow();
        if descriptors.open_files() >= MAX_OPEN_FILES {
            return Err(WasiError::TooManyOpenFiles);
        }
        Ok(descriptors.lowest_free())
    }
}

fn read_path(host: &mut impl Platform, path: u32, path_length: u32) -> Result<Vec<u8>, WasiError> {
    let size = host.checked_guest_bytes()?;
    let (start, length) = slice_of(path, path_length, size);
    if length > MAX_PATH_BYTES {
        return Err(WasiError::NameTooLong);
    }
    memory::read_exact(host, start, length)
}
