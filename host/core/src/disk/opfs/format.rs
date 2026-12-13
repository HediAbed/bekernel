use std::fmt::Write;

use super::{EXTENT_BYTES, META_FILE, OpfsDisk, disk_error};
use crate::disk::error::DiskError;
use crate::disk::header::{BLOCK_BYTES, OpfsHeader, encode_slot, slot_offset};
use crate::disk::kwsparse::KwsparseImage;
use crate::disk::sector::SECTOR_BYTES;
use crate::task::all_succeed;

const FORMAT_BATCH: usize = 256;
const UID_BYTES: usize = 16;
const HEADER_VERSION: u8 = 1;

fn new_uid(random: &dyn Fn(&mut [u8])) -> String {
    let mut bytes = [0; UID_BYTES];
    random(&mut bytes);
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

fn is_zero_block(bytes: &[u8]) -> bool {
    bytes.iter().all(|byte| *byte == 0)
}

impl OpfsDisk {
    pub async fn format(
        &self,
        identity: &str,
        size: u64,
        image: Option<&KwsparseImage>,
        origin: &str,
    ) -> Result<(), DiskError> {
        self.begin_format(identity, size, origin).await?;
        if let Some(image) = image {
            if image.block_size != BLOCK_BYTES {
                return Err(DiskError::ImageBlockSize {
                    disk: self.0.name.clone(),
                    block_size: image.block_size,
                    wanted: BLOCK_BYTES,
                });
            }
            for first in (0..image.indices.len()).step_by(FORMAT_BATCH) {
                let last = image.indices.len().min(first + FORMAT_BATCH);
                self.put_blocks(image, first..last).await?;
            }
        }
        self.complete_format().await
    }

    pub async fn begin_format(&self, identity: &str, size: u64, origin: &str) -> Result<(), DiskError> {
        if self.0.state.borrow().meta.is_none() {
            return Err(DiskError::Closed { disk: self.0.name.clone() });
        }
        if size == 0 || !size.is_multiple_of(SECTOR_BYTES) {
            return Err(DiskError::BadSize { disk: self.0.name.clone(), size });
        }
        self.idle().await;
        self.close_extents();
        let uid = {
            let runtime = &self.0.env.runtime;
            new_uid(&|target| runtime.random(target))
        };
        {
            let mut state = self.0.state.borrow_mut();
            state.dirty.clear();
            state.complete = false;
            state.extent = EXTENT_BYTES;
        }
        self.write_header(OpfsHeader {
            v: HEADER_VERSION,
            seq: 0,
            identity: identity.to_owned(),
            size,
            extent: EXTENT_BYTES,
            uid,
            generation: 0,
            complete: false,
            origin: Some(origin.to_owned()),
            from: None,
            created: Some(self.0.env.runtime.now_ms()),
            updated: None,
        })?;
        for entry in self.0.env.files.list(self.0.dir).await? {
            if entry != META_FILE {
                self.0
                    .env
                    .files
                    .remove(self.0.dir, &entry)
                    .await
                    .map_err(|error| disk_error(error, &entry))?;
            }
        }
        let mut state = self.0.state.borrow_mut();
        state.present.clear();
        state.size = size;
        Ok(())
    }

    async fn put_blocks(
        &self,
        image: &KwsparseImage,
        positions: std::ops::Range<usize>,
    ) -> Result<(), DiskError> {
        let (extent_bytes, size) = {
            let state = self.0.state.borrow();
            if state.complete || state.header.is_none() {
                return Err(DiskError::OutsideFormat { disk: self.0.name.clone(), call: "putBlocks" });
            }
            (state.extent, state.size)
        };
        let mut tasks = Vec::new();
        for position in positions {
            let block = image.indices[position];
            let bytes = image.block(position);
            if (block + 1) * BLOCK_BYTES as u64 > size {
                return Err(DiskError::BlockPastEnd { disk: self.0.name.clone(), block });
            }
            if is_zero_block(bytes) {
                continue;
            }
            let start = block * BLOCK_BYTES as u64;
            let extent = start / extent_bytes;
            tasks.push(self.write_bytes(extent, start - extent * extent_bytes, bytes));
        }
        all_succeed(tasks).await
    }

    pub async fn complete_format(&self) -> Result<(), DiskError> {
        let header = {
            let state = self.0.state.borrow();
            match &state.header {
                Some(header) if !state.complete => header.clone(),
                _ => {
                    return Err(DiskError::OutsideFormat {
                        disk: self.0.name.clone(),
                        call: "completeFormat",
                    });
                }
            }
        };
        self.idle().await;
        self.flush_dirty()?;
        self.write_header(OpfsHeader { complete: true, ..header })?;
        self.0.state.borrow_mut().complete = true;
        Ok(())
    }

    pub fn grow(&self, size: u64, identity: &str) -> Result<(), DiskError> {
        self.check()?;
        let (current, header) = {
            let state = self.0.state.borrow();
            (state.size, state.header.clone())
        };
        if size < current {
            return Err(DiskError::Shrinks { disk: self.0.name.clone(), from: current, to: size });
        }
        if !size.is_multiple_of(SECTOR_BYTES) {
            return Err(DiskError::BadSize { disk: self.0.name.clone(), size });
        }
        if let Some(header) = header {
            self.write_header(OpfsHeader { size, identity: identity.to_owned(), ..header })?;
        }
        self.0.state.borrow_mut().size = size;
        Ok(())
    }

    pub fn close(&self) {
        self.0.state.borrow_mut().detached = true;
        if let Err(error) = self.flush_dirty() {
            self.fail(&DiskError::from(error));
        }
        self.close_extents();
        let meta = self.0.state.borrow_mut().meta.take();
        if let Some(meta) = meta {
            let _ = self.0.env.files.close(meta);
        }
    }

    fn write_header(&self, mut next: OpfsHeader) -> Result<(), DiskError> {
        let (meta, previous) = {
            let state = self.0.state.borrow();
            (state.meta, state.header.as_ref().map_or(0, |header| header.seq))
        };
        let Some(meta) = meta else { return Err(DiskError::Closed { disk: self.0.name.clone() }) };
        next.seq = previous + 1;
        next.updated = Some(self.0.env.runtime.now_ms());
        let slot = encode_slot(&next)?;
        self.0.env.files.write(meta, slot_offset(next.seq), &slot)?;
        self.0.env.files.flush(meta)?;
        self.0.state.borrow_mut().header = Some(next);
        Ok(())
    }

    async fn idle(&self) {
        while !self.0.locks.is_idle() {
            self.0.locks.drained(self.0.locks.mark()).await;
        }
    }
}
