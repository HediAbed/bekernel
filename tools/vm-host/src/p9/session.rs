use std::collections::HashMap;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::sync::Arc;

use super::attr::{Attr, Kind, qid_type};
use super::host::{Access, GuestPath, SetTime, Tree, check_name};
use super::message::{self as m, Reply};
use super::wire::{
    EBADF, EBUSY, EEXIST, EINVAL, EMFILE, ENOENT, ENOTDIR, EOPNOTSUPP, EPROTO, EROFS, Errno, HEADER_BYTES,
    MAX_MESSAGE_SIZE, MIN_MESSAGE_SIZE, Qid, Reader, Writer, error_reply, frame_tag, frame_type,
};

pub const VERSION_9P2000_L: &str = "9P2000.L";
const VERSION_UNKNOWN: &str = "unknown";
const OWNER: u32 = 1000;
const FS_MAGIC: u32 = 0x0102_1997;
const FS_NAME_MAX: u32 = 255;
const GETATTR_BASIC: u64 = 0x7ff;
const BLOCK_BYTES: u64 = 512;
const IO_BLOCK_BYTES: u64 = 4096;
const FLAG_ACCESS_MASK: u32 = 0o3;
const FLAG_WRITE_ONLY: u32 = 0o1;
const FLAG_TRUNCATE: u32 = 0o1000;
const FLAG_EXCLUSIVE: u32 = 0o200;
const AT_REMOVEDIR: u32 = 0x200;
const SETATTR_MODE: u32 = 0x1;
const SETATTR_SIZE: u32 = 0x8;
const SETATTR_ATIME: u32 = 0x10;
const SETATTR_MTIME: u32 = 0x20;
const SETATTR_ATIME_SET: u32 = 0x80;
const SETATTR_MTIME_SET: u32 = 0x100;
const LOCK_SUCCESS: u8 = 0;
const LOCK_UNLOCKED: u8 = 2;
const DIRENT_TYPE_DIR: u8 = 4;
const DIRENT_TYPE_FILE: u8 = 8;
const DIRENT_TYPE_SYMLINK: u8 = 10;
const QID_VERSION_LISTING: u32 = 0;
const READDIR_HEADER_BYTES: usize = 4;
const READ_REPLY_FIXED_BYTES: usize = HEADER_BYTES + 4;
pub const MAX_FIDS: usize = 4096;
const DOT_NAME: &str = ".";
const DOTDOT_NAME: &str = "..";

#[derive(Debug)]
pub struct Export {
    pub name: String,
    pub tree: Tree,
    pub read_only: bool,
}

#[derive(Debug)]
struct Entry {
    name: String,
    kind: Kind,
    identity: u64,
}

#[derive(Debug)]
struct Fid {
    path: GuestPath,
    kind: Kind,
    file: Option<File>,
    listing: Option<Vec<Entry>>,
}

impl Fid {
    fn at(path: GuestPath, kind: Kind) -> Self {
        Self { path, kind, file: None, listing: None }
    }
}

#[derive(Debug)]
pub struct Session {
    exports: Arc<Vec<Export>>,
    attached: Option<usize>,
    message_size: u32,
    fids: HashMap<u32, Fid>,
}

fn child(parent: &[String], name: &str) -> GuestPath {
    parent.iter().cloned().chain(std::iter::once(name.to_owned())).collect()
}

fn open_access(flags: u32) -> Access {
    let access = flags & FLAG_ACCESS_MASK;
    Access { read: access != FLAG_WRITE_ONLY, write: access != 0, truncate: flags & FLAG_TRUNCATE != 0 }
}

fn dirent_type(kind: Kind) -> u8 {
    match kind {
        Kind::Dir => DIRENT_TYPE_DIR,
        Kind::File => DIRENT_TYPE_FILE,
        Kind::Symlink => DIRENT_TYPE_SYMLINK,
    }
}

fn set_time(flags: u32, now_flag: u32, set_flag: u32, seconds: u64, nanoseconds: u64) -> SetTime {
    if flags & now_flag == 0 {
        SetTime::Leave
    } else if flags & set_flag == 0 {
        SetTime::Now
    } else {
        SetTime::At { seconds, nanoseconds: u32::try_from(nanoseconds).unwrap_or(0) }
    }
}

impl Session {
    #[must_use]
    pub fn new(exports: Arc<Vec<Export>>) -> Self {
        Self {
            exports,
            attached: None,
            message_size: u32::try_from(MAX_MESSAGE_SIZE).unwrap_or(u32::MAX),
            fids: HashMap::new(),
        }
    }

    #[must_use]
    pub fn message_limit(&self) -> usize {
        usize::try_from(self.message_size).unwrap_or(MAX_MESSAGE_SIZE)
    }

    fn export(&self) -> Result<&Export, Errno> {
        self.attached.and_then(|index| self.exports.get(index)).ok_or(EPROTO)
    }

    fn tree(&self) -> Result<&Tree, Errno> {
        Ok(&self.export()?.tree)
    }

    fn guard_writable(&self) -> Result<(), Errno> {
        if self.export()?.read_only { Err(EROFS) } else { Ok(()) }
    }

    fn register(&mut self, id: u32, fid: Fid) -> Result<(), Errno> {
        if self.fids.len() >= MAX_FIDS && !self.fids.contains_key(&id) {
            return Err(EMFILE);
        }
        self.fids.insert(id, fid);
        Ok(())
    }

    fn fid(&self, id: u32) -> Result<&Fid, Errno> {
        self.fids.get(&id).ok_or(EBADF)
    }

    fn fid_mut(&mut self, id: u32) -> Result<&mut Fid, Errno> {
        self.fids.get_mut(&id).ok_or(EBADF)
    }

    fn directory(&self, id: u32) -> Result<GuestPath, Errno> {
        let fid = self.fid(id)?;
        if fid.kind == Kind::Dir { Ok(fid.path.clone()) } else { Err(ENOTDIR) }
    }

    fn entry_qid(&self, path: &[String]) -> Result<Qid, Errno> {
        Ok(self.tree()?.attr(path)?.qid())
    }

    #[must_use]
    pub fn respond(&mut self, frame: &[u8]) -> Vec<u8> {
        let tag = frame_tag(frame);
        let kind = frame_type(frame);
        match self.dispatch(kind, &mut Reader::new(frame)) {
            Ok(reply) => reply.writer.finish(reply.kind, tag),
            Err(errno) => error_reply(tag, errno),
        }
    }

    fn dispatch(&mut self, kind: u8, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        if self.attached.is_some() && m::mutates(kind) {
            self.guard_writable()?;
        }
        match kind {
            m::TVERSION => self.version(reader),
            m::TAUTH | m::TMKNOD | m::TXATTRWALK | m::TXATTRCREATE => Err(EOPNOTSUPP),
            m::TATTACH => self.attach(reader),
            m::TFLUSH => Ok(Reply::new(m::RFLUSH)),
            _ if self.attached.is_none() => Err(EPROTO),
            _ => self.dispatch_attached(kind, reader),
        }
    }

    fn dispatch_attached(&mut self, kind: u8, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        match kind {
            m::TWALK => self.walk(reader),
            m::TCLUNK => self.clunk(reader),
            m::TREMOVE => self.remove(reader),
            m::TSTATFS => self.statfs(),
            m::TLOPEN => self.lopen(reader),
            m::TLCREATE => self.lcreate(reader),
            m::TREADLINK => self.readlink(reader),
            m::TGETATTR => self.getattr(reader),
            m::TSETATTR => self.setattr(reader),
            m::TREADDIR => self.readdir(reader),
            m::TREAD => self.read(reader),
            m::TWRITE => self.write(reader),
            m::TFSYNC => self.fsync(reader),
            m::TLOCK => Ok(Reply::new(m::RLOCK).with(|w| w.u8(LOCK_SUCCESS))),
            m::TGETLOCK => {
                Ok(Reply::new(m::RGETLOCK).with(|w| w.u8(LOCK_UNLOCKED).u64(0).u64(0).u32(0).text("")))
            }
            _ => self.dispatch_namespace(kind, reader),
        }
    }

    fn dispatch_namespace(&mut self, kind: u8, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        match kind {
            m::TMKDIR => self.mkdir(reader),
            m::TSYMLINK => self.symlink(reader),
            m::TLINK => self.link(reader),
            m::TUNLINKAT => self.unlinkat(reader),
            m::TRENAME => self.rename(reader),
            m::TRENAMEAT => self.renameat(reader),
            _ => Err(EOPNOTSUPP),
        }
    }

    fn version(&mut self, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        let requested = reader.u32()?;
        let offered = reader.text()?;
        let limit = u32::try_from(MAX_MESSAGE_SIZE).unwrap_or(u32::MAX);
        let floor = u32::try_from(MIN_MESSAGE_SIZE).unwrap_or(0);
        self.message_size = requested.clamp(floor, limit);
        self.fids.clear();
        self.attached = None;
        let version = if offered.starts_with(VERSION_9P2000_L) { VERSION_9P2000_L } else { VERSION_UNKNOWN };
        let size = self.message_size;
        Ok(Reply::new(m::RVERSION).with(|w| w.u32(size).text(version)))
    }

    fn attach(&mut self, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        let fid = reader.u32()?;
        let _authentication = reader.u32()?;
        let _user = reader.text()?;
        let name = reader.text()?;
        let index = self.exports.iter().position(|export| export.name == name).ok_or(ENOENT)?;
        let attr = self.exports[index].tree.attr(&[])?;
        if attr.kind != Kind::Dir {
            return Err(ENOTDIR);
        }
        self.attached = Some(index);
        self.register(fid, Fid::at(Vec::new(), Kind::Dir))?;
        Ok(Reply::new(m::RATTACH).with(|w| w.qid(attr.qid())))
    }

    fn walk(&mut self, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        let id = reader.u32()?;
        let new_id = reader.u32()?;
        let count = usize::from(reader.u16()?);
        let start = self.fid(id)?;
        let (mut path, mut kind) = (start.path.clone(), start.kind);
        let mut qids = Vec::with_capacity(count);
        for _ in 0..count {
            let name = reader.name()?;
            match self.step(&path, kind, &name) {
                Ok((next, attr)) => {
                    qids.push(attr.qid());
                    (path, kind) = (next, attr.kind);
                }
                Err(errno) if qids.is_empty() => return Err(errno),
                Err(_) => break,
            }
        }
        if qids.len() == count {
            self.register(new_id, Fid::at(path, kind))?;
        }
        let walked = u16::try_from(qids.len()).unwrap_or(u16::MAX);
        Ok(Reply::new(m::RWALK).with(|w| {
            w.u16(walked);
            for qid in &qids {
                w.qid(*qid);
            }
            w
        }))
    }

    fn step(&self, path: &[String], kind: Kind, name: &str) -> Result<(GuestPath, Attr), Errno> {
        if kind != Kind::Dir {
            return Err(ENOTDIR);
        }
        let next = if name == DOTDOT_NAME {
            path[..path.len().saturating_sub(1)].to_vec()
        } else if name == DOT_NAME {
            path.to_vec()
        } else {
            check_name(name)?;
            child(path, name)
        };
        let attr = self.tree()?.attr(&next)?;
        Ok((next, attr))
    }

    fn clunk(&mut self, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        self.fids.remove(&reader.u32()?).ok_or(EBADF)?;
        Ok(Reply::new(m::RCLUNK))
    }

    fn remove(&mut self, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        let fid = self.fids.remove(&reader.u32()?).ok_or(EBADF)?;
        self.guard_writable()?;
        let directory = fid.kind == Kind::Dir;
        self.tree()?.remove(&fid.path, directory)?;
        Ok(Reply::new(m::RREMOVE))
    }

    fn statfs(&self) -> Result<Reply, Errno> {
        let stats = self.tree()?.stats()?;
        let block_size = u32::try_from(stats.block_size).unwrap_or(u32::MAX);
        Ok(Reply::new(m::RSTATFS).with(|w| {
            w.u32(FS_MAGIC)
                .u32(block_size)
                .u64(stats.blocks)
                .u64(stats.free)
                .u64(stats.available)
                .u64(stats.files)
                .u64(stats.files_free)
                .u64(0)
                .u32(FS_NAME_MAX)
        }))
    }

    fn lopen(&mut self, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        let id = reader.u32()?;
        let flags = reader.u32()?;
        let access = open_access(flags);
        if self.export()?.read_only && (access.write || access.truncate) {
            return Err(EROFS);
        }
        let path = self.fid(id)?.path.clone();
        let attr = self.tree()?.attr(&path)?;
        let file = if attr.kind == Kind::File { Some(self.tree()?.open_file(&path, access)?) } else { None };
        let qid = self.entry_qid(&path)?;
        let fid = self.fid_mut(id)?;
        fid.file = file;
        fid.listing = None;
        Ok(Reply::new(m::RLOPEN).with(|w| w.qid(qid).u32(0)))
    }

    fn lcreate(&mut self, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        let id = reader.u32()?;
        let name = reader.name()?;
        let flags = reader.u32()?;
        let mode = reader.u32()?;
        check_name(&name)?;
        let parent = self.directory(id)?;
        let path = child(&parent, &name);
        let file = match self.tree()?.create(&path, mode) {
            Ok(file) => file,
            Err(EEXIST) if flags & FLAG_EXCLUSIVE == 0 => self
                .tree()?
                .open_file(&path, Access { read: true, write: true, truncate: flags & FLAG_TRUNCATE != 0 })?,
            Err(errno) => return Err(errno),
        };
        let qid = self.entry_qid(&path)?;
        self.fids.insert(id, Fid { path, kind: Kind::File, file: Some(file), listing: None });
        Ok(Reply::new(m::RLCREATE).with(|w| w.qid(qid).u32(0)))
    }

    fn readlink(&self, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        let target = self.tree()?.read_link(&self.fid(reader.u32()?)?.path)?;
        Ok(Reply::new(m::RREADLINK).with(|w| w.text(&target)))
    }

    fn getattr(&self, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        let fid = self.fid(reader.u32()?)?;
        let attr = match &fid.file {
            Some(file) => Attr::of(&rustix::fs::fstat(file)?),
            None => self.tree()?.attr(&fid.path)?,
        };
        Ok(Reply::new(m::RGETATTR).with(|w| {
            w.u64(GETATTR_BASIC)
                .qid(attr.qid())
                .u32(attr.mode())
                .u32(OWNER)
                .u32(OWNER)
                .u64(attr.links)
                .u64(0);
            w.u64(attr.size).u64(IO_BLOCK_BYTES).u64(attr.size.div_ceil(BLOCK_BYTES));
            for stamp in [attr.accessed, attr.modified, attr.changed] {
                w.u64(stamp.seconds).u64(u64::from(stamp.nanoseconds));
            }
            w.u64(0).u64(0).u64(0).u64(0)
        }))
    }

    fn setattr(&mut self, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        let id = reader.u32()?;
        let valid = reader.u32()?;
        let mode = reader.u32()?;
        let _user = reader.u32()?;
        let _group = reader.u32()?;
        let size = reader.u64()?;
        let (access_seconds, access_nanos) = (reader.u64()?, reader.u64()?);
        let (modify_seconds, modify_nanos) = (reader.u64()?, reader.u64()?);
        let fid = self.fid(id)?;
        let (path, kind) = (fid.path.clone(), fid.kind);
        let tree = self.tree()?;
        if valid & SETATTR_SIZE != 0 {
            if kind != Kind::File {
                return Err(EINVAL);
            }
            tree.truncate(&path, size)?;
        }
        if valid & SETATTR_MODE != 0 && kind != Kind::Symlink {
            tree.set_mode(&path, mode)?;
        }
        let accessed = set_time(valid, SETATTR_ATIME, SETATTR_ATIME_SET, access_seconds, access_nanos);
        let modified = set_time(valid, SETATTR_MTIME, SETATTR_MTIME_SET, modify_seconds, modify_nanos);
        if valid & (SETATTR_ATIME | SETATTR_MTIME) != 0 {
            tree.set_times(&path, accessed, modified)?;
        }
        Ok(Reply::new(m::RSETATTR))
    }

    fn listing(&self, path: &[String]) -> Result<Vec<Entry>, Errno> {
        let tree = self.tree()?;
        let here = tree.attr(path)?;
        let parent = tree.attr(&path[..path.len().saturating_sub(1)])?;
        let mut entries = vec![
            Entry { name: DOT_NAME.to_owned(), kind: Kind::Dir, identity: here.identity() },
            Entry { name: DOTDOT_NAME.to_owned(), kind: Kind::Dir, identity: parent.identity() },
        ];
        for (name, attr) in tree.list(path)? {
            entries.push(Entry { name, kind: attr.kind, identity: attr.identity() });
        }
        Ok(entries)
    }

    fn readdir(&mut self, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        let id = reader.u32()?;
        let offset = usize::try_from(reader.u64()?).unwrap_or(usize::MAX);
        let count = usize::try_from(reader.u32()?).unwrap_or(0);
        let path = self.directory(id)?;
        if offset == 0 || self.fid(id)?.listing.is_none() {
            let entries = self.listing(&path)?;
            self.fid_mut(id)?.listing = Some(entries);
        }
        let budget = count.min(self.message_limit() - HEADER_BYTES - READDIR_HEADER_BYTES);
        let entries = self.fid(id)?.listing.as_deref().unwrap_or_default();
        let mut data = Writer::new();
        for (index, entry) in entries.iter().enumerate().skip(offset) {
            let before = data.len();
            data.u8(qid_type(entry.kind)).u32(QID_VERSION_LISTING).u64(entry.identity);
            data.u64(u64::try_from(index + 1).unwrap_or(u64::MAX))
                .u8(dirent_type(entry.kind))
                .text(&entry.name);
            if data.len() - HEADER_BYTES > budget {
                data.truncate_to(before);
                break;
            }
        }
        let written = data.body().to_vec();
        let length = u32::try_from(written.len()).unwrap_or(u32::MAX);
        Ok(Reply::new(m::RREADDIR).with(|w| w.u32(length).data(&written)))
    }

    fn open_file(&self, id: u32) -> Result<&File, Errno> {
        self.fid(id)?.file.as_ref().ok_or(EBADF)
    }

    fn read(&self, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        let id = reader.u32()?;
        let offset = reader.u64()?;
        let wanted =
            usize::try_from(reader.u32()?).unwrap_or(0).min(self.message_limit() - READ_REPLY_FIXED_BYTES);
        let file = self.open_file(id)?;
        let mut buffer = vec![0; wanted];
        let mut filled = 0;
        while filled < wanted {
            let read = file.read_at(&mut buffer[filled..], offset + u64::try_from(filled).unwrap_or(0))?;
            if read == 0 {
                break;
            }
            filled += read;
        }
        let length = u32::try_from(filled).unwrap_or(0);
        Ok(Reply::new(m::RREAD).with(|w| w.u32(length).data(&buffer[..filled])))
    }

    fn write(&self, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        let id = reader.u32()?;
        let offset = reader.u64()?;
        let count = usize::try_from(reader.u32()?).unwrap_or(0);
        let data = reader.bytes(count)?;
        self.open_file(id)?.write_all_at(data, offset)?;
        let written = u32::try_from(count).unwrap_or(0);
        Ok(Reply::new(m::RWRITE).with(|w| w.u32(written)))
    }

    fn fsync(&self, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        if let Some(file) = &self.fid(reader.u32()?)?.file {
            file.sync_all()?;
        }
        Ok(Reply::new(m::RFSYNC))
    }

    fn mkdir(&mut self, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        let parent = self.directory(reader.u32()?)?;
        let name = reader.name()?;
        let mode = reader.u32()?;
        check_name(&name)?;
        let path = child(&parent, &name);
        self.tree()?.make_directory(&path, mode)?;
        let qid = self.entry_qid(&path)?;
        Ok(Reply::new(m::RMKDIR).with(|w| w.qid(qid)))
    }

    fn symlink(&mut self, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        let parent = self.directory(reader.u32()?)?;
        let name = reader.name()?;
        let target = reader.text()?;
        check_name(&name)?;
        let path = child(&parent, &name);
        self.tree()?.make_symlink(&path, &target)?;
        let qid = self.entry_qid(&path)?;
        Ok(Reply::new(m::RSYMLINK).with(|w| w.qid(qid)))
    }

    fn link(&mut self, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        let parent = self.directory(reader.u32()?)?;
        let target = self.fid(reader.u32()?)?.path.clone();
        let name = reader.name()?;
        check_name(&name)?;
        self.tree()?.hard_link(&target, &child(&parent, &name))?;
        Ok(Reply::new(m::RLINK))
    }

    fn unlinkat(&mut self, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        let parent = self.directory(reader.u32()?)?;
        let name = reader.name()?;
        let flags = reader.u32()?;
        check_name(&name)?;
        self.tree()?.remove(&child(&parent, &name), flags & AT_REMOVEDIR != 0)?;
        Ok(Reply::new(m::RUNLINKAT))
    }

    fn rename(&mut self, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        let from = self.fid(reader.u32()?)?.path.clone();
        let parent = self.directory(reader.u32()?)?;
        let name = reader.name()?;
        check_name(&name)?;
        self.move_path(&from, &child(&parent, &name))?;
        Ok(Reply::new(m::RRENAME))
    }

    fn renameat(&mut self, reader: &mut Reader<'_>) -> Result<Reply, Errno> {
        let old_parent = self.directory(reader.u32()?)?;
        let old_name = reader.name()?;
        let new_parent = self.directory(reader.u32()?)?;
        let new_name = reader.name()?;
        check_name(&old_name)?;
        check_name(&new_name)?;
        self.move_path(&child(&old_parent, &old_name), &child(&new_parent, &new_name))?;
        Ok(Reply::new(m::RRENAMEAT))
    }

    fn move_path(&mut self, from: &[String], to: &[String]) -> Result<(), Errno> {
        if from.is_empty() {
            return Err(EBUSY);
        }
        if to.starts_with(from) && to.len() != from.len() {
            return Err(EINVAL);
        }
        self.tree()?.rename(from, to)?;
        for fid in self.fids.values_mut().filter(|fid| fid.path.starts_with(from)) {
            let rest = fid.path[from.len()..].to_vec();
            fid.path = to.iter().cloned().chain(rest).collect();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::p9::wire::RLERROR;

    const ROOT_FID: u32 = 1;
    const WORK_FID: u32 = 2;
    const TAG: u16 = 7;
    const NO_AUTH: u32 = u32::MAX;
    const READ_ONLY_FLAGS: u32 = 0;
    const WRITE_FLAGS: u32 = 2;
    const MODE: u32 = 0o644;
    const LISTING_BYTES: u32 = 4096;
    const READ_BYTES: u32 = 100;

    fn export(directory: &tempfile::TempDir, read_only: bool) -> Session {
        let exports =
            vec![Export { name: "fs0".to_owned(), tree: Tree::open(directory.path()).unwrap(), read_only }];
        let mut session = Session::new(Arc::new(exports));
        let version = session.send(m::TVERSION, |w| w.u32(1 << 20).text(VERSION_9P2000_L));
        assert_eq!(version[4], m::RVERSION);
        let attach = session.send(m::TATTACH, |w| w.u32(ROOT_FID).u32(NO_AUTH).text("user").text("fs0"));
        assert_eq!(attach[4], m::RATTACH);
        session
    }

    impl Session {
        fn send(&mut self, kind: u8, fill: impl FnOnce(&mut Writer) -> &mut Writer) -> Vec<u8> {
            let mut writer = Writer::new();
            fill(&mut writer);
            let frame = writer.finish(kind, TAG);
            self.respond(&frame)
        }
    }

    fn errno_of(reply: &[u8]) -> Option<i64> {
        (reply[4] == RLERROR)
            .then(|| i64::from(u32::from_le_bytes([reply[7], reply[8], reply[9], reply[10]])))
    }

    fn walk(session: &mut Session, to: u32, names: &[&str]) -> Vec<u8> {
        session.send(m::TWALK, |w| {
            w.u32(ROOT_FID).u32(to).u16(u16::try_from(names.len()).unwrap());
            for name in names {
                w.text(name);
            }
            w
        })
    }

    #[test]
    fn version_negotiation_clamps_the_message_size_and_refuses_other_protocols() {
        let mut session = Session::new(Arc::new(Vec::new()));
        let reply = session.send(m::TVERSION, |w| w.u32(1).text("9P2000.L"));
        assert_eq!(u32::from_le_bytes([reply[7], reply[8], reply[9], reply[10]]) as usize, MIN_MESSAGE_SIZE);
        let reply = session.send(m::TVERSION, |w| w.u32(1 << 30).text("9P2000"));
        assert_eq!(u32::from_le_bytes([reply[7], reply[8], reply[9], reply[10]]) as usize, MAX_MESSAGE_SIZE);
        assert_eq!(&reply[13..], VERSION_UNKNOWN.as_bytes());
    }

    #[test]
    fn a_walk_reads_creates_and_writes_files_through_fids() {
        let directory = tempfile::tempdir().unwrap();
        let mut session = export(&directory, false);
        let created = session.send(m::TWALK, |w| w.u32(ROOT_FID).u32(WORK_FID).u16(0));
        assert_eq!(created[4], m::RWALK);
        let reply =
            session.send(m::TLCREATE, |w| w.u32(WORK_FID).text("note.txt").u32(WRITE_FLAGS).u32(MODE).u32(0));
        assert_eq!(reply[4], m::RLCREATE);
        let reply = session.send(m::TWRITE, |w| w.u32(WORK_FID).u64(0).u32(5).data(b"hello"));
        assert_eq!(reply[4], m::RWRITE);
        let reply = session.send(m::TREAD, |w| w.u32(WORK_FID).u64(1).u32(READ_BYTES));
        assert_eq!(reply[4], m::RREAD);
        assert_eq!(&reply[11..], b"ello");
        assert_eq!(fs::read(directory.path().join("note.txt")).unwrap(), b"hello");
    }

    #[test]
    fn getattr_reports_host_permissions_with_a_fixed_owner_and_rounded_up_blocks() {
        let directory = tempfile::tempdir().unwrap();
        fs::write(directory.path().join("f"), vec![1_u8; 513]).unwrap();
        let mut session = export(&directory, false);
        assert_eq!(walk(&mut session, WORK_FID, &["f"])[4], m::RWALK);
        let reply = session.send(m::TGETATTR, |w| w.u32(WORK_FID).u64(GETATTR_BASIC));
        assert_eq!(reply[4], m::RGETATTR);
        let field = |at: usize| u32::from_le_bytes([reply[at], reply[at + 1], reply[at + 2], reply[at + 3]]);
        assert_eq!(field(7 + 8 + 13 + 4), OWNER);
        assert_eq!(field(7 + 8 + 13 + 8), OWNER);
        let size_at = 7 + 8 + 13 + 4 + 4 + 4 + 8 + 8;
        let size = u64::from_le_bytes(reply[size_at..size_at + 8].try_into().unwrap());
        let blocks = u64::from_le_bytes(reply[size_at + 16..size_at + 24].try_into().unwrap());
        assert_eq!((size, blocks), (513, 2));
    }

    #[test]
    fn a_walk_never_goes_through_a_symlink_and_a_partial_walk_reports_how_far_it_got() {
        let directory = tempfile::tempdir().unwrap();
        fs::create_dir(directory.path().join("real")).unwrap();
        std::os::unix::fs::symlink("real", directory.path().join("alias")).unwrap();
        let mut session = export(&directory, false);
        assert_eq!(errno_of(&walk(&mut session, WORK_FID, &["alias", "x"])), None);
        let reply = walk(&mut session, WORK_FID + 1, &["alias", "x"]);
        assert_eq!(u16::from_le_bytes([reply[7], reply[8]]), 1);
        assert_eq!(errno_of(&walk(&mut session, WORK_FID + 2, &["missing"])), Some(ENOENT.0));
        assert_eq!(errno_of(&walk(&mut session, WORK_FID + 3, &[".."])), None);
        assert_eq!(errno_of(&walk(&mut session, WORK_FID + 4, &["a/b"])), Some(EINVAL.0));
    }

    #[test]
    fn a_read_only_export_refuses_every_change_with_erofs_but_still_reads() {
        let directory = tempfile::tempdir().unwrap();
        fs::write(directory.path().join("f"), b"data").unwrap();
        let mut session = export(&directory, true);
        assert_eq!(walk(&mut session, WORK_FID, &["f"])[4], m::RWALK);
        let open_for_write = session.send(m::TLOPEN, |w| w.u32(WORK_FID).u32(WRITE_FLAGS));
        assert_eq!(errno_of(&open_for_write), Some(EROFS.0));
        let open = session.send(m::TLOPEN, |w| w.u32(WORK_FID).u32(READ_ONLY_FLAGS));
        assert_eq!(open[4], m::RLOPEN);
        let read = session.send(m::TREAD, |w| w.u32(WORK_FID).u64(0).u32(READ_BYTES));
        assert_eq!(&read[11..], b"data");
        let mkdir = session.send(m::TMKDIR, |w| w.u32(ROOT_FID).text("d").u32(0o755).u32(0));
        assert_eq!(errno_of(&mkdir), Some(EROFS.0));
        let unlink = session.send(m::TUNLINKAT, |w| w.u32(ROOT_FID).text("f").u32(0));
        assert_eq!(errno_of(&unlink), Some(EROFS.0));
        let remove = session.send(m::TREMOVE, |w| w.u32(WORK_FID));
        assert_eq!(errno_of(&remove), Some(EROFS.0));
        assert!(directory.path().join("f").exists());
    }

    #[test]
    fn readdir_lists_dot_entries_first_and_resumes_after_an_offset() {
        let directory = tempfile::tempdir().unwrap();
        fs::write(directory.path().join("a"), b"").unwrap();
        let mut session = export(&directory, false);
        let names = |reply: &[u8]| -> Vec<String> {
            let mut reader = Reader::new(reply);
            let _ = reader.u32();
            let mut found = Vec::new();
            while let Ok(bytes) = reader.bytes(13 + 8 + 1) {
                let _ = bytes;
                found.push(reader.name().unwrap());
            }
            found
        };
        let open = session.send(m::TLOPEN, |w| w.u32(ROOT_FID).u32(READ_ONLY_FLAGS));
        assert_eq!(open[4], m::RLOPEN);
        let all = session.send(m::TREADDIR, |w| w.u32(ROOT_FID).u64(0).u32(LISTING_BYTES));
        assert_eq!(names(&all), [".", "..", "a"]);
        let rest = session.send(m::TREADDIR, |w| w.u32(ROOT_FID).u64(2).u32(LISTING_BYTES));
        assert_eq!(names(&rest), ["a"]);
        let end = session.send(m::TREADDIR, |w| w.u32(ROOT_FID).u64(3).u32(LISTING_BYTES));
        assert_eq!(names(&end), Vec::<String>::new());
    }

    #[test]
    fn renaming_a_directory_moves_the_fids_below_it_and_a_name_cannot_move_into_itself() {
        let directory = tempfile::tempdir().unwrap();
        fs::create_dir_all(directory.path().join("d/e")).unwrap();
        fs::write(directory.path().join("d/e/f"), b"x").unwrap();
        let mut session = export(&directory, false);
        assert_eq!(walk(&mut session, WORK_FID, &["d", "e", "f"])[4], m::RWALK);
        let rename = session.send(m::TRENAMEAT, |w| w.u32(ROOT_FID).text("d").u32(ROOT_FID).text("g"));
        assert_eq!(rename[4], m::RRENAMEAT);
        let attr = session.send(m::TGETATTR, |w| w.u32(WORK_FID).u64(GETATTR_BASIC));
        assert_eq!(attr[4], m::RGETATTR);
        assert!(directory.path().join("g/e/f").exists());
        assert_eq!(walk(&mut session, WORK_FID + 1, &["g", "e"])[4], m::RWALK);
        let inside = session.send(m::TRENAMEAT, |w| w.u32(ROOT_FID).text("g").u32(WORK_FID + 1).text("h"));
        assert_eq!(errno_of(&inside), Some(EINVAL.0));
    }

    #[test]
    fn a_walked_directory_replaced_by_a_symlink_is_refused_for_create_mkdir_symlink_unlink_rename_and_list() {
        let directory = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("victim"), b"keep").unwrap();
        fs::create_dir(directory.path().join("d")).unwrap();
        let mut session = export(&directory, false);
        assert_eq!(walk(&mut session, WORK_FID, &["d"])[4], m::RWALK);
        fs::remove_dir(directory.path().join("d")).unwrap();
        std::os::unix::fs::symlink(outside.path(), directory.path().join("d")).unwrap();
        let create =
            session.send(m::TLCREATE, |w| w.u32(WORK_FID).text("new").u32(WRITE_FLAGS).u32(MODE).u32(0));
        assert!(errno_of(&create).is_some());
        let mkdir = session.send(m::TMKDIR, |w| w.u32(WORK_FID).text("sub").u32(0o755).u32(0));
        assert!(errno_of(&mkdir).is_some());
        let link = session.send(m::TSYMLINK, |w| w.u32(WORK_FID).text("l").text("x").u32(0));
        assert!(errno_of(&link).is_some());
        let unlink = session.send(m::TUNLINKAT, |w| w.u32(WORK_FID).text("victim").u32(0));
        assert!(errno_of(&unlink).is_some());
        let rename =
            session.send(m::TRENAMEAT, |w| w.u32(WORK_FID).text("victim").u32(ROOT_FID).text("moved"));
        assert!(errno_of(&rename).is_some());
        let open = session.send(m::TLOPEN, |w| w.u32(WORK_FID).u32(READ_ONLY_FLAGS));
        let listing = session.send(m::TREADDIR, |w| w.u32(WORK_FID).u64(0).u32(LISTING_BYTES));
        assert!(errno_of(&open).is_some() || errno_of(&listing).is_some());
        assert_eq!(fs::read(outside.path().join("victim")).unwrap(), b"keep");
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 1);
        assert!(!directory.path().join("moved").exists());
    }

    #[test]
    fn a_session_refuses_fids_beyond_its_limit_with_emfile() {
        let directory = tempfile::tempdir().unwrap();
        let mut session = export(&directory, false);
        for id in 0..u32::try_from(MAX_FIDS).unwrap() {
            let reply = session.send(m::TWALK, |w| w.u32(ROOT_FID).u32(WORK_FID + id).u16(0));
            assert!(reply[4] == m::RWALK || errno_of(&reply) == Some(EMFILE.0));
        }
        let over = session.send(m::TWALK, |w| w.u32(ROOT_FID).u32(u32::MAX - 1).u16(0));
        assert_eq!(errno_of(&over), Some(EMFILE.0));
        let again = session.send(m::TWALK, |w| w.u32(ROOT_FID).u32(WORK_FID).u16(0));
        assert_eq!(again[4], m::RWALK);
    }

    #[test]
    fn auth_and_xattrs_are_unsupported_and_an_unattached_session_refuses_file_messages() {
        let mut session = Session::new(Arc::new(Vec::new()));
        assert_eq!(errno_of(&session.send(m::TAUTH, |w| w.u32(1).text("u").text("fs0"))), Some(EOPNOTSUPP.0));
        assert_eq!(errno_of(&session.send(m::TWALK, |w| w.u32(1).u32(2).u16(0))), Some(EPROTO.0));
        assert_eq!(
            errno_of(&session.send(m::TATTACH, |w| w.u32(1).u32(0).text("u").text("nope"))),
            Some(ENOENT.0)
        );
    }
}
