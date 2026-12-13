use std::borrow::Cow;

use super::pieces::{Piece, pieces};
use super::{EXTENT_PREFIX, OpfsDisk, disk_error};
use crate::disk::error::DiskError;
use crate::disk::segment::Segment;
use crate::handle::Handle;
use crate::platform::{FileError, FileErrorKind};
use crate::task::all_succeed;

const ZERO_CHUNK_BYTES: usize = 1_048_576;

enum Source<'a> {
    Guest { address: u64, length: usize },
    Bytes(Cow<'a, [u8]>),
}

impl OpfsDisk {
    pub async fn read(&self, offset: u64, segments: &[Segment]) -> Result<(), DiskError> {
        self.check()?;
        let extent = self.0.state.borrow().extent;
        let mut tasks = Vec::new();
        let mut at = offset;
        for segment in segments {
            for piece in pieces(at, segment.length as u64, extent) {
                tasks.push(self.read_piece(piece, segment.address + piece.start));
            }
            at += segment.length as u64;
        }
        all_succeed(tasks).await
    }

    pub async fn write(&self, offset: u64, segments: &[Segment]) -> Result<(), DiskError> {
        self.check()?;
        let extent = self.0.state.borrow().extent;
        let mut tasks = Vec::new();
        let mut at = offset;
        for segment in segments {
            for piece in pieces(at, segment.length as u64, extent) {
                tasks.push(self.write_piece(piece, segment.address + piece.start));
            }
            at += segment.length as u64;
        }
        all_succeed(tasks).await
    }

    pub async fn write_zeroes(&self, offset: u64, length: u64) -> Result<(), DiskError> {
        self.check()?;
        let (extent, size) = {
            let state = self.0.state.borrow();
            (state.extent, state.size)
        };
        let tasks = pieces(offset, length, extent)
            .into_iter()
            .map(|piece| {
                let span = extent.min(size.saturating_sub(piece.extent * extent));
                let whole = piece.in_extent == 0 && piece.end - piece.start >= span;
                self.zero_piece(piece, whole)
            })
            .collect();
        all_succeed(tasks).await
    }

    pub async fn flush(&self) -> Result<(), DiskError> {
        self.check()?;
        let sequence = self.0.flushes.begin();
        self.0.locks.drained(self.0.locks.mark()).await;
        match self.flush_dirty() {
            Ok(()) => {
                self.0.flushes.done(sequence);
                Ok(())
            }
            Err(error) => {
                let error = DiskError::from(error);
                self.fail(&error);
                Err(error)
            }
        }
    }

    async fn read_piece(&self, piece: Piece, address: u64) -> Result<(), DiskError> {
        let _guard = self.0.locks.acquire(piece.extent).await;
        let length = piece.length();
        let count = match self.existing_file(piece.extent).await? {
            Some(file) => self.read_guest_all(file, piece.in_extent, address, length)?,
            None => 0,
        };
        if count < length {
            self.0.env.guest.zero(address + count as u64, length - count);
        }
        Ok(())
    }

    fn read_guest_all(&self, file: Handle, at: u64, address: u64, length: usize) -> Result<usize, DiskError> {
        let mut total = 0;
        while total < length {
            let count = self.0.env.files.read_guest(
                file,
                at + total as u64,
                address + total as u64,
                length - total,
            )?;
            if count == 0 {
                break;
            }
            total += count;
        }
        Ok(total)
    }

    async fn write_piece(&self, piece: Piece, address: u64) -> Result<(), DiskError> {
        let owned = (!self.ready(piece.extent, true)).then(|| {
            let mut copy = vec![0; piece.length()];
            self.0.env.guest.load(address, &mut copy);
            copy
        });
        let source = owned.map_or(Source::Guest { address, length: piece.length() }, |bytes| {
            Source::Bytes(Cow::Owned(bytes))
        });
        let outcome = self.write_locked(piece.extent, piece.in_extent, source).await;
        self.reporting(outcome)
    }

    pub(super) async fn write_bytes(&self, extent: u64, at: u64, bytes: &[u8]) -> Result<(), DiskError> {
        let source = if self.ready(extent, true) {
            Source::Bytes(Cow::Borrowed(bytes))
        } else {
            Source::Bytes(Cow::Owned(bytes.to_vec()))
        };
        self.write_locked(extent, at, source).await
    }

    async fn write_locked(&self, extent: u64, at: u64, source: Source<'_>) -> Result<(), DiskError> {
        let _guard = self.0.locks.acquire(extent).await;
        let file = self.created_file(extent).await?;
        self.put(file, extent, &source, at)
    }

    fn put(&self, file: Handle, extent: u64, source: &Source<'_>, at: u64) -> Result<(), DiskError> {
        let files = &self.0.env.files;
        let (written, wanted) = match source {
            Source::Guest { address, length } => (files.write_guest(file, at, *address, *length)?, *length),
            Source::Bytes(bytes) => (files.write(file, at, bytes)?, bytes.len()),
        };
        if written != wanted {
            return Err(DiskError::ShortWrite { disk: self.0.name.clone(), extent, written, wanted });
        }
        self.0.state.borrow_mut().dirty.insert(extent);
        Ok(())
    }

    async fn zero_piece(&self, piece: Piece, whole: bool) -> Result<(), DiskError> {
        let outcome = async {
            let _guard = self.0.locks.acquire(piece.extent).await;
            if !self.0.state.borrow().present.contains(&piece.extent) {
                return Ok(());
            }
            if whole {
                return self.drop_extent(piece.extent).await;
            }
            match self.existing_file(piece.extent).await? {
                Some(file) => self.zero_in(file, piece),
                None => Ok(()),
            }
        }
        .await;
        self.reporting(outcome)
    }

    fn zero_in(&self, file: Handle, piece: Piece) -> Result<(), DiskError> {
        let end = (piece.in_extent + (piece.end - piece.start)).min(self.0.env.files.length(file)?);
        let zeroes = vec![
            0;
            ZERO_CHUNK_BYTES.min(
                usize::try_from(end.saturating_sub(piece.in_extent)).unwrap_or(ZERO_CHUNK_BYTES)
            )
        ];
        let mut position = piece.in_extent;
        while position < end {
            let count = zeroes.len().min(usize::try_from(end - position).unwrap_or(zeroes.len()));
            self.put(file, piece.extent, &Source::Bytes(Cow::Borrowed(&zeroes[..count])), position)?;
            position += count as u64;
        }
        Ok(())
    }

    async fn drop_extent(&self, extent: u64) -> Result<(), DiskError> {
        let closing = {
            let mut state = self.0.state.borrow_mut();
            state.dirty.remove(&extent);
            state.open.iter().position(|(open, _)| *open == extent).map(|at| state.open.remove(at).1)
        };
        if let Some(file) = closing {
            let _ = self.0.env.files.close(file);
        }
        let name = extent_name(extent);
        self.0.env.files.remove(self.0.dir, &name).await.map_err(|error| disk_error(error, &name))?;
        self.0.state.borrow_mut().present.remove(&extent);
        Ok(())
    }

    pub(super) fn ready(&self, extent: u64, create: bool) -> bool {
        if self.0.locks.is_locked(extent) {
            return false;
        }
        let state = self.0.state.borrow();
        state.open.iter().any(|(open, _)| *open == extent) || (!create && !state.present.contains(&extent))
    }

    fn cached(&self, extent: u64) -> Option<Handle> {
        let mut state = self.0.state.borrow_mut();
        let at = state.open.iter().position(|(open, _)| *open == extent)?;
        let entry = state.open.remove(at);
        state.open.push(entry);
        Some(entry.1)
    }

    async fn created_file(&self, extent: u64) -> Result<Handle, DiskError> {
        if let Some(file) = self.cached(extent) {
            return Ok(file);
        }
        let name = extent_name(extent);
        let file =
            self.0.env.files.open(self.0.dir, &name, true).await.map_err(|error| disk_error(error, &name))?;
        self.adopt(extent, file)?;
        Ok(file)
    }

    async fn existing_file(&self, extent: u64) -> Result<Option<Handle>, DiskError> {
        if let Some(file) = self.cached(extent) {
            return Ok(Some(file));
        }
        if !self.0.state.borrow().present.contains(&extent) {
            return Ok(None);
        }
        let name = extent_name(extent);
        match self.0.env.files.open(self.0.dir, &name, false).await {
            Ok(file) => {
                self.adopt(extent, file)?;
                Ok(Some(file))
            }
            Err(FileError { kind: FileErrorKind::NotFound, .. }) => {
                self.0.state.borrow_mut().present.remove(&extent);
                Ok(None)
            }
            Err(error) => Err(disk_error(error, &name)),
        }
    }

    fn adopt(&self, extent: u64, file: Handle) -> Result<(), DiskError> {
        if self.0.state.borrow().meta.is_none() {
            let _ = self.0.env.files.close(file);
            return Err(DiskError::Closed { disk: self.0.name.clone() });
        }
        self.evict()?;
        let mut state = self.0.state.borrow_mut();
        state.open.push((extent, file));
        state.present.insert(extent);
        Ok(())
    }

    fn evict(&self) -> Result<(), DiskError> {
        let candidates: Vec<(u64, Handle)> = self.0.state.borrow().open.clone();
        for (extent, file) in candidates {
            if self.0.state.borrow().open.len() < self.0.max_open {
                break;
            }
            if self.0.locks.is_locked(extent) {
                continue;
            }
            if self.0.state.borrow().dirty.contains(&extent) {
                self.0.env.files.flush(file)?;
                self.0.state.borrow_mut().dirty.remove(&extent);
            }
            let _ = self.0.env.files.close(file);
            self.0.state.borrow_mut().open.retain(|(open, _)| *open != extent);
        }
        Ok(())
    }

    pub(super) fn flush_dirty(&self) -> Result<(), FileError> {
        let dirty: Vec<u64> = self.0.state.borrow().dirty.iter().copied().collect();
        for extent in dirty {
            let file =
                self.0.state.borrow().open.iter().find(|(open, _)| *open == extent).map(|(_, file)| *file);
            if let Some(file) = file {
                self.0.env.files.flush(file)?;
            }
            self.0.state.borrow_mut().dirty.remove(&extent);
        }
        Ok(())
    }

    pub(super) fn close_extents(&self) {
        let open = std::mem::take(&mut self.0.state.borrow_mut().open);
        for (_, file) in open {
            let _ = self.0.env.files.close(file);
        }
    }
}

fn extent_name(extent: u64) -> String {
    format!("{EXTENT_PREFIX}{extent}")
}
