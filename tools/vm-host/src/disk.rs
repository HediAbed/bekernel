use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use host_core::{LAYER_HEAD_BYTES, NotErofs, verify_layer_head, whole_sectors};

#[derive(Debug, thiserror::Error)]
pub enum DiskError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error(transparent)]
    NotErofs(#[from] NotErofs),
}

#[derive(Debug)]
pub struct FileDisk {
    file: File,
    path: PathBuf,
    size: u64,
    read_only: bool,
}

impl FileDisk {
    pub fn open(path: &Path, read_only: bool) -> Result<Self, DiskError> {
        let failed = |source| DiskError::Io { path: path.to_path_buf(), source };
        let file = OpenOptions::new().read(true).write(!read_only).open(path).map_err(failed)?;
        let length = file.metadata().map_err(failed)?.len();
        Ok(Self { file, path: path.to_path_buf(), size: whole_sectors(length), read_only })
    }

    #[must_use]
    pub fn size(&self) -> u64 {
        self.size
    }

    #[must_use]
    pub fn read_only(&self) -> bool {
        self.read_only
    }

    pub fn read(&self, offset: u64, target: &mut [u8]) -> io::Result<()> {
        let mut done = 0;
        while done < target.len() {
            let count = self.file.read_at(&mut target[done..], offset + done as u64)?;
            if count == 0 {
                target[done..].fill(0);
                break;
            }
            done += count;
        }
        Ok(())
    }

    pub fn write(&self, offset: u64, bytes: &[u8]) -> io::Result<()> {
        self.file.write_all_at(bytes, offset)
    }

    pub fn flush(&self) -> io::Result<()> {
        self.file.sync_data()
    }

    pub fn verify_layer(&self, log: &mut dyn FnMut(&str)) -> Result<(), DiskError> {
        let length = usize::try_from(self.size.min(LAYER_HEAD_BYTES)).unwrap_or(0);
        let mut head = vec![0; length];
        self.read(0, &mut head).map_err(|source| DiskError::Io { path: self.path.clone(), source })?;
        Ok(verify_layer_head(&head, &self.path.display().to_string(), log)?)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn temporary(bytes: &[u8]) -> tempfile::NamedTempFile {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(bytes).unwrap();
        file
    }

    #[test]
    fn the_size_is_the_file_size_rounded_down_to_whole_sectors() {
        let file = temporary(&[7; 1500]);
        assert_eq!(FileDisk::open(file.path(), true).unwrap().size(), 1024);
    }

    #[test]
    fn a_read_past_the_end_of_the_file_is_filled_with_zeros() {
        let file = temporary(&[7; 8]);
        let disk = FileDisk::open(file.path(), true).unwrap();
        let mut target = [9; 16];
        disk.read(4, &mut target).unwrap();
        assert_eq!(target, [7, 7, 7, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn a_write_reaches_the_file_and_a_read_only_disk_refuses_it() {
        let file = temporary(&[0; 1024]);
        let disk = FileDisk::open(file.path(), false).unwrap();
        disk.write(512, b"data").unwrap();
        disk.flush().unwrap();
        assert_eq!(&std::fs::read(file.path()).unwrap()[512..516], b"data");
        let read_only = FileDisk::open(file.path(), true).unwrap();
        assert!(read_only.write(0, b"x").is_err());
    }

    #[test]
    fn a_file_that_is_not_an_erofs_image_is_refused() {
        let file = temporary(&[0; 4096]);
        let disk = FileDisk::open(file.path(), true).unwrap();
        assert!(matches!(disk.verify_layer(&mut |_| {}), Err(DiskError::NotErofs(_))));
    }
}
