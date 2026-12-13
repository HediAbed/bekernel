use kernel_abi::GZIP_MAGIC;
use miniz_oxide::inflate::decompress_to_vec;

use crate::bytes::array_at;
use crate::checksum::crc32;

const DEFLATE_METHOD: u8 = 8;
const FIXED_HEADER_BYTES: usize = 10;
const FLAGS_AT: usize = 3;
const FLAG_HEADER_CRC: u8 = 2;
const FLAG_EXTRA: u8 = 4;
const FLAG_NAME: u8 = 8;
const FLAG_COMMENT: u8 = 16;
const HEADER_CRC_BYTES: usize = 2;
const EXTRA_LENGTH_BYTES: usize = 2;
const TRAILER_BYTES: usize = 8;
const SIZE_TRAILER_AT: usize = 4;

#[derive(Debug, thiserror::Error)]
pub enum GzipError {
    #[error("the gzip stream is incomplete")]
    Truncated,
    #[error("the stream does not use the deflate method")]
    Method,
    #[error("the deflate data is corrupt: {0:?}")]
    Inflate(miniz_oxide::inflate::TINFLStatus),
    #[error("the stream announces {announced} bytes and holds {actual}")]
    Size { announced: u32, actual: usize },
    #[error("the checksum of the data is {actual:08x}, expected {announced:08x}")]
    Checksum { announced: u32, actual: u32 },
}

#[must_use]
pub fn is_gzip(bytes: &[u8]) -> bool {
    bytes.starts_with(&GZIP_MAGIC)
}

fn skip_terminated(bytes: &[u8], from: usize) -> Result<usize, GzipError> {
    let length = bytes
        .get(from..)
        .and_then(|rest| rest.iter().position(|byte| *byte == 0))
        .ok_or(GzipError::Truncated)?;
    Ok(from + length + 1)
}

fn body_start(bytes: &[u8]) -> Result<usize, GzipError> {
    if bytes.len() < FIXED_HEADER_BYTES + TRAILER_BYTES {
        return Err(GzipError::Truncated);
    }
    if bytes[GZIP_MAGIC.len()] != DEFLATE_METHOD {
        return Err(GzipError::Method);
    }
    let flags = bytes[FLAGS_AT];
    let mut at = FIXED_HEADER_BYTES;
    if flags & FLAG_EXTRA != 0 {
        let length = bytes.get(at..at + EXTRA_LENGTH_BYTES).ok_or(GzipError::Truncated)?;
        at += EXTRA_LENGTH_BYTES + usize::from(u16::from_le_bytes([length[0], length[1]]));
    }
    if flags & FLAG_NAME != 0 {
        at = skip_terminated(bytes, at)?;
    }
    if flags & FLAG_COMMENT != 0 {
        at = skip_terminated(bytes, at)?;
    }
    if flags & FLAG_HEADER_CRC != 0 {
        at += HEADER_CRC_BYTES;
    }
    Ok(at)
}

pub fn gunzip(bytes: &[u8]) -> Result<Vec<u8>, GzipError> {
    let start = body_start(bytes)?;
    let end = bytes.len() - TRAILER_BYTES;
    let body = bytes.get(start..end).ok_or(GzipError::Truncated)?;
    let inflated = decompress_to_vec(body).map_err(|failure| GzipError::Inflate(failure.status))?;
    let trailer = &bytes[end..];
    let announced_crc = u32::from_le_bytes(array_at(trailer, 0));
    let announced = u32::from_le_bytes(array_at(trailer, SIZE_TRAILER_AT));
    if usize::try_from(announced).ok() != Some(inflated.len()) {
        return Err(GzipError::Size { announced, actual: inflated.len() });
    }
    let actual_crc = crc32(&inflated);
    if announced_crc != actual_crc {
        return Err(GzipError::Checksum { announced: announced_crc, actual: actual_crc });
    }
    Ok(inflated)
}

pub fn gunzip_if_needed(bytes: Vec<u8>) -> Result<Vec<u8>, GzipError> {
    if is_gzip(&bytes) { gunzip(&bytes) } else { Ok(bytes) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO_GZIP: [u8; 25] = [
        0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0, 0x86, 0xa6, 0x10, 0x36, 5,
        0, 0, 0,
    ];

    fn hello() -> Vec<u8> {
        HELLO_GZIP.to_vec()
    }

    #[test]
    fn inflates_a_stream_and_checks_its_announced_size() {
        assert_eq!(gunzip(&hello()).unwrap(), b"hello");
    }

    #[test]
    fn refuses_a_stream_whose_size_trailer_lies() {
        let mut bytes = hello();
        let last = bytes.len() - SIZE_TRAILER_AT;
        bytes[last] = 6;
        assert!(matches!(gunzip(&bytes), Err(GzipError::Size { announced: 6, actual: 5 })));
    }

    #[test]
    fn refuses_data_whose_checksum_does_not_match() {
        let mut bytes = hello();
        let crc_at = bytes.len() - TRAILER_BYTES;
        bytes[crc_at] ^= 1;
        assert!(matches!(gunzip(&bytes), Err(GzipError::Checksum { .. })));
    }

    #[test]
    fn skips_the_optional_header_fields_before_the_deflate_data() {
        let plain = hello();
        let mut bytes = plain[..FLAGS_AT].to_vec();
        bytes.push(FLAG_EXTRA | FLAG_NAME | FLAG_COMMENT | FLAG_HEADER_CRC);
        bytes.extend_from_slice(&plain[FLAGS_AT + 1..FIXED_HEADER_BYTES]);
        bytes.extend_from_slice(&[2, 0, 9, 9]);
        bytes.extend_from_slice(b"name\0");
        bytes.extend_from_slice(b"comment\0");
        bytes.extend_from_slice(&[0, 0]);
        bytes.extend_from_slice(&plain[FIXED_HEADER_BYTES..]);
        assert_eq!(gunzip(&bytes).unwrap(), b"hello");
    }

    #[test]
    fn a_stream_that_is_not_deflate_or_is_cut_short_is_refused() {
        let mut bytes = hello();
        bytes[2] = 0;
        assert!(matches!(gunzip(&bytes), Err(GzipError::Method)));
        assert!(matches!(gunzip(&hello()[..FIXED_HEADER_BYTES]), Err(GzipError::Truncated)));
    }

    #[test]
    fn leaves_bytes_that_are_not_gzip_alone() {
        assert_eq!(gunzip_if_needed(b"KWSPARS1".to_vec()).unwrap(), b"KWSPARS1");
    }
}
