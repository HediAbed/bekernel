use miniz_oxide::deflate::compress_to_vec_zlib;

use crate::display::{BYTES_PER_PIXEL, Frame};
use host_core::checksum::crc32;

const SIGNATURE: [u8; 8] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
const BIT_DEPTH: u8 = 8;
const COLOR_TYPE_RGBA: u8 = 6;
const COMPRESSION_METHOD: u8 = 0;
const FILTER_METHOD: u8 = 0;
const INTERLACE_NONE: u8 = 0;
const FILTER_NONE: u8 = 0;
const DEFLATE_LEVEL: u8 = 6;
const CHUNK_TYPE_BYTES: usize = 4;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PngError {
    #[error("a picture of {width} by {height} pixels is empty")]
    Empty { width: u32, height: u32 },
    #[error("a picture of {width} by {height} pixels does not hold {actual} bytes of pixels")]
    SizeMismatch { width: u32, height: u32, actual: usize },
    #[error("a chunk of {0} bytes does not fit a PNG chunk")]
    ChunkTooLarge(usize),
}

fn chunk(kind: [u8; CHUNK_TYPE_BYTES], data: &[u8], out: &mut Vec<u8>) -> Result<(), PngError> {
    let length = u32::try_from(data.len()).map_err(|_| PngError::ChunkTooLarge(data.len()))?;
    out.extend_from_slice(&length.to_be_bytes());
    let start = out.len();
    out.extend_from_slice(&kind);
    out.extend_from_slice(data);
    let checksum = crc32(&out[start..]);
    out.extend_from_slice(&checksum.to_be_bytes());
    Ok(())
}

fn checked_row_bytes(frame: &Frame) -> Result<usize, PngError> {
    if frame.width == 0 || frame.height == 0 {
        return Err(PngError::Empty { width: frame.width, height: frame.height });
    }
    let row_bytes = usize::try_from(frame.width).unwrap_or(usize::MAX).saturating_mul(BYTES_PER_PIXEL);
    let wanted = row_bytes.saturating_mul(usize::try_from(frame.height).unwrap_or(usize::MAX));
    if frame.rgba.len() != wanted {
        return Err(PngError::SizeMismatch {
            width: frame.width,
            height: frame.height,
            actual: frame.rgba.len(),
        });
    }
    Ok(row_bytes)
}

pub fn encode_png(frame: &Frame) -> Result<Vec<u8>, PngError> {
    let row_bytes = checked_row_bytes(frame)?;
    let mut header = Vec::new();
    header.extend_from_slice(&frame.width.to_be_bytes());
    header.extend_from_slice(&frame.height.to_be_bytes());
    header.extend_from_slice(&[
        BIT_DEPTH,
        COLOR_TYPE_RGBA,
        COMPRESSION_METHOD,
        FILTER_METHOD,
        INTERLACE_NONE,
    ]);
    let mut raw = Vec::with_capacity(frame.rgba.len() + frame.rgba.len() / row_bytes);
    for row in frame.rgba.chunks_exact(row_bytes) {
        raw.push(FILTER_NONE);
        raw.extend_from_slice(row);
    }
    let mut png = SIGNATURE.to_vec();
    chunk(*b"IHDR", &header, &mut png)?;
    chunk(*b"IDAT", &compress_to_vec_zlib(&raw, DEFLATE_LEVEL), &mut png)?;
    chunk(*b"IEND", &[], &mut png)?;
    Ok(png)
}

#[cfg(test)]
mod tests {
    use miniz_oxide::inflate::decompress_to_vec_zlib;

    use super::*;

    fn chunks_of(png: &[u8]) -> Vec<(String, Vec<u8>)> {
        let mut found = Vec::new();
        let mut at = SIGNATURE.len();
        while at < png.len() {
            let length = usize::try_from(u32::from_be_bytes(png[at..at + 4].try_into().unwrap())).unwrap();
            let kind = String::from_utf8(png[at + 4..at + 8].to_vec()).unwrap();
            let data = png[at + 8..at + 8 + length].to_vec();
            let stored = u32::from_be_bytes(png[at + 8 + length..at + 12 + length].try_into().unwrap());
            assert_eq!(stored, crc32(&png[at + 4..at + 8 + length]));
            found.push((kind, data));
            at += 12 + length;
        }
        found
    }

    #[test]
    fn a_frame_becomes_a_png_whose_header_and_pixels_read_back() {
        let rgba = vec![1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255];
        let png = encode_png(&Frame { width: 2, height: 2, rgba: rgba.clone() }).unwrap();
        assert_eq!(&png[..SIGNATURE.len()], &SIGNATURE);
        let chunks = chunks_of(&png);
        let names: Vec<&str> = chunks.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["IHDR", "IDAT", "IEND"]);
        assert_eq!(chunks[0].1, [0, 0, 0, 2, 0, 0, 0, 2, 8, 6, 0, 0, 0]);
        let raw = decompress_to_vec_zlib(&chunks[1].1).unwrap();
        let mut expected = vec![0];
        expected.extend_from_slice(&rgba[..8]);
        expected.push(0);
        expected.extend_from_slice(&rgba[8..]);
        assert_eq!(raw, expected);
    }

    #[test]
    fn an_empty_or_inconsistent_frame_is_refused() {
        let empty = Frame { width: 0, height: 4, rgba: Vec::new() };
        assert_eq!(encode_png(&empty), Err(PngError::Empty { width: 0, height: 4 }));
        let short = Frame { width: 2, height: 2, rgba: vec![0; 4] };
        assert!(matches!(encode_png(&short), Err(PngError::SizeMismatch { .. })));
    }
}
