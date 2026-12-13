use rustix::fs::{FileType, Stat};

use super::wire::Qid;

pub const QID_TYPE_DIR: u8 = 0x80;
pub const QID_TYPE_SYMLINK: u8 = 0x02;
pub const QID_TYPE_FILE: u8 = 0;
pub const MODE_DIR: u32 = 0o040_000;
pub const MODE_REGULAR: u32 = 0o100_000;
pub const MODE_SYMLINK: u32 = 0o120_000;
pub const PERMISSION_BITS: u32 = 0o7777;
const DEVICE_SHIFT: u32 = 40;
const VERSION_MIXER: u32 = 0x9e37_79b1;
const MICROS_PER_SECOND: u64 = 1_000_000;
const NANOS_PER_MICRO: u32 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Dir,
    File,
    Symlink,
}

#[derive(Debug, Clone, Copy)]
pub struct Stamp {
    pub seconds: u64,
    pub nanoseconds: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct Attr {
    pub kind: Kind,
    pub permissions: u32,
    pub size: u64,
    pub links: u64,
    pub accessed: Stamp,
    pub modified: Stamp,
    pub changed: Stamp,
    pub inode: u64,
    pub device: u64,
}

fn stamp(seconds: i64, nanoseconds: u64) -> Stamp {
    Stamp {
        seconds: u64::try_from(seconds).unwrap_or(0),
        nanoseconds: u32::try_from(nanoseconds).unwrap_or(0),
    }
}

impl Attr {
    #[must_use]
    pub fn of(stat: &Stat) -> Self {
        let kind = match FileType::from_raw_mode(stat.st_mode) {
            FileType::Directory => Kind::Dir,
            FileType::Symlink => Kind::Symlink,
            _ => Kind::File,
        };
        Self {
            kind,
            permissions: stat.st_mode & PERMISSION_BITS,
            size: u64::try_from(stat.st_size).unwrap_or(0),
            links: stat.st_nlink,
            accessed: stamp(stat.st_atime, stat.st_atime_nsec),
            modified: stamp(stat.st_mtime, stat.st_mtime_nsec),
            changed: stamp(stat.st_ctime, stat.st_ctime_nsec),
            inode: stat.st_ino,
            device: stat.st_dev,
        }
    }

    #[must_use]
    pub fn mode(&self) -> u32 {
        let kind = match self.kind {
            Kind::Dir => MODE_DIR,
            Kind::File => MODE_REGULAR,
            Kind::Symlink => MODE_SYMLINK,
        };
        kind | self.permissions
    }

    #[must_use]
    pub fn identity(&self) -> u64 {
        identity(self.inode, self.device)
    }

    #[must_use]
    pub fn qid(&self) -> Qid {
        let micros = self.modified.seconds * MICROS_PER_SECOND
            + u64::from(self.modified.nanoseconds / NANOS_PER_MICRO);
        let stamp = u32::try_from(micros % (u64::from(u32::MAX) + 1)).unwrap_or_default();
        let size = u32::try_from(self.size % (u64::from(u32::MAX) + 1)).unwrap_or_default();
        let version = (stamp ^ size.wrapping_mul(VERSION_MIXER)).max(1);
        Qid { kind: qid_type(self.kind), version, path: self.identity() }
    }
}

#[must_use]
pub fn identity(inode: u64, device: u64) -> u64 {
    if device == 0 { inode } else { (device << DEVICE_SHIFT) ^ inode }
}

#[must_use]
pub fn qid_type(kind: Kind) -> u8 {
    match kind {
        Kind::Dir => QID_TYPE_DIR,
        Kind::Symlink => QID_TYPE_SYMLINK,
        Kind::File => QID_TYPE_FILE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_inode_on_a_device_is_mixed_with_the_device_and_on_device_zero_is_itself() {
        assert_eq!(identity(7, 0), 7);
        assert_eq!(identity(7, 2), (2 << DEVICE_SHIFT) ^ 7);
    }

    #[test]
    fn a_directory_has_the_directory_qid_type_and_mode() {
        let stat = rustix::fs::stat(std::env::temp_dir()).unwrap();
        let attr = Attr::of(&stat);
        assert_eq!(attr.kind, Kind::Dir);
        assert_eq!(attr.qid().kind, QID_TYPE_DIR);
        assert_eq!(attr.mode() & MODE_DIR, MODE_DIR);
        assert_ne!(attr.qid().version, 0);
    }
}
