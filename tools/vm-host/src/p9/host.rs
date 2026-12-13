use std::fs::File;
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;

use rustix::fs::{
    AtFlags, CWD, Dir, Mode, OFlags, ResolveFlags, Timespec, Timestamps, UTIME_NOW, UTIME_OMIT, fchmod,
    fstat, fstatvfs, ftruncate, linkat, mkdirat, openat, openat2, readlinkat, renameat, statat, symlinkat,
    unlinkat, utimensat,
};

use super::attr::{Attr, Kind, PERMISSION_BITS};
use super::wire::{EILSEQ, EINVAL, EISDIR, ENAMETOOLONG, EPERM, Errno};

const MAX_NAME_BYTES: usize = 255;
const CURRENT_DIRECTORY: &str = ".";
const SEPARATOR: &str = "/";
const CONFINED: ResolveFlags =
    ResolveFlags::BENEATH.union(ResolveFlags::NO_SYMLINKS).union(ResolveFlags::NO_MAGICLINKS);
const DIRECTORY_FLAGS: OFlags = OFlags::PATH.union(OFlags::DIRECTORY).union(OFlags::CLOEXEC);
const OPEN_FLAGS: OFlags =
    OFlags::NOFOLLOW.union(OFlags::CLOEXEC).union(OFlags::NONBLOCK).union(OFlags::NOCTTY);

pub type GuestPath = Vec<String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Access {
    pub read: bool,
    pub write: bool,
    pub truncate: bool,
}

#[derive(Debug, Clone, Copy)]
pub enum SetTime {
    Leave,
    Now,
    At { seconds: u64, nanoseconds: u32 },
}

#[derive(Debug, Clone, Copy)]
pub struct FsStats {
    pub block_size: u64,
    pub blocks: u64,
    pub free: u64,
    pub available: u64,
    pub files: u64,
    pub files_free: u64,
}

#[derive(Debug)]
pub struct Tree {
    root: OwnedFd,
}

pub fn check_name(name: &str) -> Result<(), Errno> {
    let forbidden =
        name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\0');
    if forbidden {
        return Err(EINVAL);
    }
    if name.len() > MAX_NAME_BYTES { Err(ENAMETOOLONG) } else { Ok(()) }
}

fn timespec(time: SetTime) -> Timespec {
    match time {
        SetTime::Leave => Timespec { tv_sec: 0, tv_nsec: UTIME_OMIT },
        SetTime::Now => Timespec { tv_sec: 0, tv_nsec: UTIME_NOW },
        SetTime::At { seconds, nanoseconds } => {
            Timespec { tv_sec: i64::try_from(seconds).unwrap_or(i64::MAX), tv_nsec: i64::from(nanoseconds) }
        }
    }
}

fn mode_of(bits: u32) -> Mode {
    Mode::from_bits_truncate(bits & PERMISSION_BITS)
}

fn access_flags(access: Access) -> OFlags {
    let mut flags = match (access.read, access.write) {
        (true, true) => OFlags::RDWR,
        (false, true) => OFlags::WRONLY,
        _ => OFlags::RDONLY,
    };
    if access.truncate {
        flags |= OFlags::TRUNC;
    }
    flags
}

fn split(path: &[String]) -> Result<(&[String], &str), Errno> {
    let (name, parent) = path.split_last().ok_or(EINVAL)?;
    check_name(name)?;
    Ok((parent, name))
}

impl Tree {
    pub fn open(root: &Path) -> Result<Self, Errno> {
        let fd = openat(CWD, root, OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC, Mode::empty())?;
        Ok(Self { root: fd })
    }

    fn directory(&self, path: &[String]) -> Result<OwnedFd, Errno> {
        path.iter().try_for_each(|part| check_name(part))?;
        let relative = if path.is_empty() { CURRENT_DIRECTORY.to_owned() } else { path.join(SEPARATOR) };
        Ok(openat2(&self.root, relative, DIRECTORY_FLAGS, Mode::empty(), CONFINED)?)
    }

    pub fn attr(&self, path: &[String]) -> Result<Attr, Errno> {
        match split(path) {
            Ok((parent, name)) => {
                let directory = self.directory(parent)?;
                Ok(Attr::of(&statat(&directory, name, AtFlags::SYMLINK_NOFOLLOW)?))
            }
            Err(_) if path.is_empty() => Ok(Attr::of(&fstat(&self.root)?)),
            Err(errno) => Err(errno),
        }
    }

    pub fn open_file(&self, path: &[String], access: Access) -> Result<File, Errno> {
        let (parent, name) = split(path)?;
        let directory = self.directory(parent)?;
        let fd = openat(&directory, name, access_flags(access) | OPEN_FLAGS, Mode::empty())?;
        match Attr::of(&fstat(&fd)?).kind {
            Kind::File => Ok(File::from(fd)),
            Kind::Dir => Err(EISDIR),
            Kind::Symlink => Err(EPERM),
        }
    }

    pub fn create(&self, path: &[String], mode: u32) -> Result<File, Errno> {
        let (parent, name) = split(path)?;
        let directory = self.directory(parent)?;
        let flags = OFlags::RDWR | OFlags::CREATE | OFlags::EXCL | OPEN_FLAGS;
        Ok(File::from(openat(&directory, name, flags, mode_of(mode))?))
    }

    pub fn make_directory(&self, path: &[String], mode: u32) -> Result<(), Errno> {
        let (parent, name) = split(path)?;
        Ok(mkdirat(self.directory(parent)?, name, mode_of(mode))?)
    }

    pub fn make_symlink(&self, path: &[String], target: &str) -> Result<(), Errno> {
        let (parent, name) = split(path)?;
        Ok(symlinkat(target, self.directory(parent)?, name)?)
    }

    pub fn read_link(&self, path: &[String]) -> Result<String, Errno> {
        let (parent, name) = split(path)?;
        let target = readlinkat(self.directory(parent)?, name, Vec::new())?;
        target.into_string().map_err(|_| EILSEQ)
    }

    pub fn remove(&self, path: &[String], directory: bool) -> Result<(), Errno> {
        let (parent, name) = split(path)?;
        let flags = if directory { AtFlags::REMOVEDIR } else { AtFlags::empty() };
        Ok(unlinkat(self.directory(parent)?, name, flags)?)
    }

    pub fn rename(&self, from: &[String], to: &[String]) -> Result<(), Errno> {
        let (from_parent, from_name) = split(from)?;
        let (to_parent, to_name) = split(to)?;
        let (from_directory, to_directory) = (self.directory(from_parent)?, self.directory(to_parent)?);
        Ok(renameat(from_directory, from_name, to_directory, to_name)?)
    }

    pub fn hard_link(&self, target: &[String], path: &[String]) -> Result<(), Errno> {
        if self.attr(target)?.kind != Kind::File {
            return Err(EPERM);
        }
        let (target_parent, target_name) = split(target)?;
        let (parent, name) = split(path)?;
        let (target_directory, directory) = (self.directory(target_parent)?, self.directory(parent)?);
        Ok(linkat(target_directory, target_name, directory, name, AtFlags::empty())?)
    }

    pub fn truncate(&self, path: &[String], size: u64) -> Result<(), Errno> {
        let access = Access { read: false, write: true, truncate: false };
        let file = self.open_file(path, access)?;
        Ok(ftruncate(file, size)?)
    }

    pub fn set_mode(&self, path: &[String], mode: u32) -> Result<(), Errno> {
        let file = self.open_file(path, Access { read: true, write: false, truncate: false });
        match file {
            Ok(file) => Ok(fchmod(file, mode_of(mode))?),
            Err(EISDIR) => {
                let (parent, name) = split(path)?;
                let directory = self.directory(parent)?;
                let flags = OFlags::RDONLY | OFlags::DIRECTORY | OPEN_FLAGS;
                Ok(fchmod(openat(&directory, name, flags, Mode::empty())?, mode_of(mode))?)
            }
            Err(errno) => Err(errno),
        }
    }

    pub fn set_times(&self, path: &[String], accessed: SetTime, modified: SetTime) -> Result<(), Errno> {
        let (parent, name) = split(path)?;
        let times = Timestamps { last_access: timespec(accessed), last_modification: timespec(modified) };
        Ok(utimensat(self.directory(parent)?, name, &times, AtFlags::SYMLINK_NOFOLLOW)?)
    }

    pub fn stats(&self) -> Result<FsStats, Errno> {
        let stats = fstatvfs(&self.root)?;
        Ok(FsStats {
            block_size: stats.f_bsize,
            blocks: stats.f_blocks,
            free: stats.f_bfree,
            available: stats.f_bavail,
            files: stats.f_files,
            files_free: stats.f_ffree,
        })
    }

    pub fn list(&self, path: &[String]) -> Result<Vec<(String, Attr)>, Errno> {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        let directory = if path.is_empty() {
            openat(&self.root, CURRENT_DIRECTORY, flags, Mode::empty())?
        } else {
            let (parent, name) = split(path)?;
            openat(self.directory(parent)?, name, flags | OFlags::NOFOLLOW, Mode::empty())?
        };
        let mut entries = Vec::new();
        for entry in Dir::read_from(&directory)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().to_str() else { continue };
            if name == "." || name == ".." {
                continue;
            }
            if let Ok(stat) = statat(directory.as_fd(), entry.file_name(), AtFlags::SYMLINK_NOFOLLOW) {
                entries.push((name.to_owned(), Attr::of(&stat)));
            }
        }
        Ok(entries)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use super::super::wire::EEXIST;
    use super::*;

    fn tree() -> (tempfile::TempDir, Tree) {
        let directory = tempfile::tempdir().unwrap();
        let tree = Tree::open(directory.path()).unwrap();
        (directory, tree)
    }

    fn path(parts: &[&str]) -> GuestPath {
        parts.iter().map(|part| (*part).to_owned()).collect()
    }

    fn read_only() -> Access {
        Access { read: true, write: false, truncate: false }
    }

    #[test]
    fn names_with_separators_dots_or_nul_are_refused_and_long_ones_too() {
        for name in ["", ".", "..", "a/b", "a\0b"] {
            assert_eq!(check_name(name), Err(EINVAL), "{name:?}");
        }
        assert_eq!(check_name(&"x".repeat(MAX_NAME_BYTES + 1)), Err(ENAMETOOLONG));
        assert_eq!(check_name("fine.txt"), Ok(()));
    }

    #[test]
    fn a_created_file_is_exclusive_and_written_content_reads_back() {
        let (_directory, tree) = tree();
        let mut file = tree.create(&path(&["a"]), 0o640).unwrap();
        file.write_all(b"hello").unwrap();
        assert_eq!(tree.create(&path(&["a"]), 0o640).unwrap_err(), EEXIST);
        let mut reopened = tree.open_file(&path(&["a"]), read_only()).unwrap();
        let mut text = String::new();
        reopened.read_to_string(&mut text).unwrap();
        assert_eq!(text, "hello");
        assert_eq!(tree.attr(&path(&["a"])).unwrap().permissions, 0o640);
    }

    #[test]
    fn a_symlink_is_never_followed_on_open_and_reads_back_its_target() {
        let (_directory, tree) = tree();
        tree.make_symlink(&path(&["link"]), "/etc/passwd").unwrap();
        assert!(tree.open_file(&path(&["link"]), read_only()).is_err());
        assert_eq!(tree.read_link(&path(&["link"])).unwrap(), "/etc/passwd");
        assert_eq!(tree.attr(&path(&["link"])).unwrap().kind, Kind::Symlink);
    }

    #[test]
    fn a_directory_cannot_be_opened_as_a_file_and_lists_its_entries() {
        let (_directory, tree) = tree();
        tree.make_directory(&path(&["d"]), 0o755).unwrap();
        tree.create(&path(&["d", "f"]), 0o644).unwrap();
        assert_eq!(tree.open_file(&path(&["d"]), read_only()).unwrap_err(), EISDIR);
        let names: Vec<String> =
            tree.list(&path(&["d"])).unwrap().into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["f"]);
    }

    #[test]
    fn rename_link_and_remove_change_the_tree_and_a_link_to_a_directory_is_refused() {
        let (_directory, tree) = tree();
        tree.create(&path(&["a"]), 0o644).unwrap();
        tree.rename(&path(&["a"]), &path(&["b"])).unwrap();
        tree.hard_link(&path(&["b"]), &path(&["c"])).unwrap();
        assert_eq!(tree.attr(&path(&["b"])).unwrap().links, 2);
        tree.remove(&path(&["b"]), false).unwrap();
        tree.make_directory(&path(&["d"]), 0o755).unwrap();
        assert_eq!(tree.hard_link(&path(&["d"]), &path(&["e"])).unwrap_err(), EPERM);
        tree.remove(&path(&["d"]), true).unwrap();
    }

    #[test]
    fn truncate_and_the_time_setters_change_the_attributes() {
        let (_directory, tree) = tree();
        tree.create(&path(&["a"]), 0o644).unwrap().write_all(b"12345").unwrap();
        tree.truncate(&path(&["a"]), 2).unwrap();
        assert_eq!(tree.attr(&path(&["a"])).unwrap().size, 2);
        let at = SetTime::At { seconds: 1_000_000, nanoseconds: 5 };
        tree.set_times(&path(&["a"]), at, at).unwrap();
        let attr = tree.attr(&path(&["a"])).unwrap();
        assert_eq!((attr.modified.seconds, attr.modified.nanoseconds), (1_000_000, 5));
        tree.set_mode(&path(&["a"]), 0o600).unwrap();
        assert_eq!(tree.attr(&path(&["a"])).unwrap().permissions, 0o600);
    }

    #[test]
    fn every_operation_through_a_directory_replaced_by_a_symlink_is_refused() {
        let (_directory, tree) = tree();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("victim"), b"keep").unwrap();
        std::fs::write(outside.path().join("source"), b"keep").unwrap();
        tree.make_directory(&path(&["d"]), 0o755).unwrap();
        tree.create(&path(&["d", "inner"]), 0o644).unwrap();
        tree.remove(&path(&["d", "inner"]), false).unwrap();
        tree.remove(&path(&["d"]), true).unwrap();
        tree.make_symlink(&path(&["d"]), outside.path().to_str().unwrap()).unwrap();
        let through = |name: &str| path(&["d", name]);
        assert!(tree.create(&through("new"), 0o644).is_err());
        assert!(tree.make_directory(&through("sub"), 0o755).is_err());
        assert!(tree.make_symlink(&through("l"), "x").is_err());
        assert!(tree.remove(&through("victim"), false).is_err());
        assert!(tree.rename(&through("victim"), &path(&["moved"])).is_err());
        assert!(tree.hard_link(&through("victim"), &path(&["h"])).is_err());
        assert!(tree.open_file(&through("victim"), read_only()).is_err());
        assert!(tree.truncate(&through("victim"), 0).is_err());
        assert!(tree.set_mode(&through("victim"), 0o777).is_err());
        assert!(tree.set_times(&through("victim"), SetTime::Now, SetTime::Now).is_err());
        assert!(tree.list(&path(&["d"])).is_err());
        assert!(tree.attr(&through("victim")).is_err());
        assert_eq!(std::fs::read(outside.path().join("victim")).unwrap(), b"keep");
        assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 2);
    }
}
