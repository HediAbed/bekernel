use std::fs::{self, OpenOptions};
use std::io;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use host_core::{ImageError, KwsparseImage, decode_kwsparse};

const TEMPORARY_SUFFIX: &str = "tmp";

#[derive(Debug, thiserror::Error)]
pub enum KwsparseError {
    #[error(transparent)]
    Image(#[from] ImageError),
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
}

fn write_blocks(image: &KwsparseImage, path: &Path) -> io::Result<()> {
    let file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.set_len(image.size)?;
    for (position, block) in image.indices.iter().enumerate() {
        file.write_all_at(image.block(position), block * image.block_size as u64)?;
    }
    file.sync_all()
}

fn temporary_path(path: &Path) -> PathBuf {
    let name = path.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    path.with_file_name(format!(".{name}.{}.{TEMPORARY_SUFFIX}", std::process::id()))
}

pub fn create_image(path: &Path, template: Vec<u8>, total_bytes: u64) -> Result<(), KwsparseError> {
    let image = decode_kwsparse(template)?;
    let failed = |source| KwsparseError::Io { path: path.to_path_buf(), source };
    let temporary = temporary_path(path);
    let _ = fs::remove_file(&temporary);
    let written = write_blocks(&image, &temporary);
    let linked = written.and_then(|()| fs::hard_link(&temporary, path));
    let _ = fs::remove_file(&temporary);
    linked.map_err(failed)?;
    OpenOptions::new().write(true).open(path).and_then(|file| file.set_len(total_bytes)).map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: u32 = 512;
    const MAGIC: &[u8; 8] = b"KWSPARS1";

    fn template(size: u64, blocks: &[(u64, u8)]) -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(&size.to_le_bytes());
        bytes.extend_from_slice(&BLOCK.to_le_bytes());
        bytes.extend_from_slice(&u32::try_from(blocks.len()).unwrap().to_le_bytes());
        for (index, _) in blocks {
            bytes.extend_from_slice(&index.to_le_bytes());
        }
        for (_, fill) in blocks {
            bytes.extend(std::iter::repeat_n(*fill, BLOCK as usize));
        }
        bytes
    }

    #[test]
    fn two_images_in_one_directory_with_the_same_stem_do_not_collide_and_a_stale_temporary_is_replaced() {
        let directory = tempfile::tempdir().unwrap();
        let (first, second) = (directory.path().join("data.img"), directory.path().join("data.raw"));
        fs::write(temporary_path(&first), "stale").unwrap();
        create_image(&first, template(4096, &[]), 4096).unwrap();
        create_image(&second, template(4096, &[]), 4096).unwrap();
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 2);
    }

    #[test]
    fn creates_a_sparse_image_of_the_requested_size_holding_only_the_template_blocks() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("disk.img");
        create_image(&path, template(4096, &[(2, 7)]), 1 << 20).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 1 << 20);
        assert_eq!(bytes[1024], 7);
        assert_eq!(bytes[0], 0);
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
        assert!(create_image(&path, template(4096, &[]), 1 << 20).is_err());
    }
}
