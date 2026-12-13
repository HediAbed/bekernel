use crate::bytes::{u32_at, u64_at};
use crate::gzip::{GzipError, gunzip_if_needed};

const MAGIC: &[u8; 8] = b"KWSPARS1";
const HEADER_BYTES: usize = 24;
const SIZE_AT: usize = 8;
const BLOCK_SIZE_AT: usize = 16;
const BLOCK_COUNT_AT: usize = 20;
const INDEX_BYTES: usize = 8;
const MIN_BLOCK_BYTES: u32 = 512;

#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error(transparent)]
    Gzip(#[from] GzipError),
    #[error("not a kwsparse image: {0}")]
    Format(String),
}

#[derive(Debug)]
pub struct KwsparseImage {
    pub size: u64,
    pub block_size: usize,
    pub indices: Vec<u64>,
    data: Vec<u8>,
}

impl KwsparseImage {
    #[must_use]
    pub fn block(&self, position: usize) -> &[u8] {
        &self.data[position * self.block_size..(position + 1) * self.block_size]
    }
}

fn format_error(text: impl Into<String>) -> ImageError {
    ImageError::Format(text.into())
}

pub fn decode(bytes: Vec<u8>) -> Result<KwsparseImage, ImageError> {
    let mut bytes = gunzip_if_needed(bytes)?;
    if bytes.len() < HEADER_BYTES || &bytes[..MAGIC.len()] != MAGIC {
        return Err(format_error("bad magic or truncated header"));
    }
    let size = u64_at(&bytes, SIZE_AT);
    let block_size = u32_at(&bytes, BLOCK_SIZE_AT);
    let count =
        usize::try_from(u32_at(&bytes, BLOCK_COUNT_AT)).map_err(|_| format_error("too many blocks"))?;
    if block_size < MIN_BLOCK_BYTES || !block_size.is_power_of_two() {
        return Err(format_error(format!("bad block size {block_size}")));
    }
    let block_bytes = usize::try_from(block_size).map_err(|_| format_error("block size"))?;
    let data_at = count
        .checked_mul(INDEX_BYTES)
        .and_then(|indexes| indexes.checked_add(HEADER_BYTES))
        .ok_or_else(|| format_error("too many blocks"))?;
    let expected = count
        .checked_mul(block_bytes)
        .and_then(|data| data.checked_add(data_at))
        .ok_or_else(|| format_error("too many blocks"))?;
    if bytes.len() != expected {
        return Err(format_error(format!("{} bytes, expected {expected} for {count} blocks", bytes.len())));
    }
    let mut indices = Vec::with_capacity(count);
    let mut previous: Option<u64> = None;
    for position in 0..count {
        let block = u64_at(&bytes, HEADER_BYTES + INDEX_BYTES * position);
        let end = block.checked_add(1).and_then(|next| next.checked_mul(u64::from(block_size)));
        if previous.is_some_and(|before| block <= before) || end.is_none_or(|end| end > size) {
            return Err(format_error(format!("bad or unsorted block index {block}")));
        }
        indices.push(block);
        previous = Some(block);
    }
    bytes.drain(..data_at);
    Ok(KwsparseImage { size, block_size: block_bytes, indices, data: bytes })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: u32 = 512;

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
    fn decodes_the_blocks_and_their_positions() {
        let image = decode(template(4096, &[(1, 7), (5, 9)])).unwrap();
        assert_eq!((image.size, image.indices.clone()), (4096, vec![1, 5]));
        assert_eq!(image.block(1)[0], 9);
    }

    #[test]
    fn refuses_unsorted_blocks_and_blocks_past_the_size() {
        assert!(decode(template(4096, &[(5, 1), (1, 1)])).is_err());
        assert!(decode(template(1024, &[(2, 1)])).is_err());
    }

    #[test]
    fn a_block_index_that_overflows_the_offset_arithmetic_is_refused() {
        assert!(decode(template(4096, &[(u64::MAX, 1)])).is_err());
        assert!(decode(template(4096, &[(u64::MAX / u64::from(BLOCK), 1)])).is_err());
    }

    #[test]
    fn a_block_count_that_does_not_match_the_data_is_refused() {
        let mut bytes = template(4096, &[(1, 1)]);
        bytes.pop();
        assert!(decode(bytes).is_err());
        let mut huge = template(4096, &[]);
        huge[BLOCK_COUNT_AT..BLOCK_COUNT_AT + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode(huge).is_err());
    }

    #[test]
    fn a_truncated_header_and_a_wrong_magic_are_refused() {
        assert!(matches!(decode(vec![0; 4]), Err(ImageError::Format(_))));
        let mut wrong = template(4096, &[]);
        wrong[0] = b'X';
        assert!(matches!(decode(wrong), Err(ImageError::Format(_))));
    }
}
