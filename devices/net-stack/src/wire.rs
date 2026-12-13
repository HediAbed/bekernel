use thiserror::Error;

pub const U16_BYTES: usize = 2;
pub const U32_BYTES: usize = 4;
const WORD_BITS: u32 = 16;
const WORD_MASK: u64 = 0xffff;
const BYTE_BITS: u32 = 8;
const BYTE_MASK: u64 = 0xff;
const LOW_32: u64 = 0xffff_ffff;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum Fault {
    #[error("Offset is outside the bounds of the DataView")]
    OutOfBounds,
}

fn window<const N: usize>(bytes: &[u8], at: usize) -> Result<[u8; N], Fault> {
    at.checked_add(N)
        .and_then(|end| bytes.get(at..end))
        .and_then(|part| <[u8; N]>::try_from(part).ok())
        .ok_or(Fault::OutOfBounds)
}

pub fn array_at<const N: usize>(bytes: &[u8], at: usize) -> [u8; N] {
    window::<N>(bytes, at).unwrap_or([0; N])
}

pub fn be16(bytes: &[u8], at: usize) -> Result<u16, Fault> {
    window::<U16_BYTES>(bytes, at).map(u16::from_be_bytes)
}

pub fn be32(bytes: &[u8], at: usize) -> Result<u32, Fault> {
    window::<U32_BYTES>(bytes, at).map(u32::from_be_bytes)
}

pub fn byte(bytes: &[u8], at: usize) -> Result<u8, Fault> {
    bytes.get(at).copied().ok_or(Fault::OutOfBounds)
}

pub fn put(target: &mut [u8], at: usize, source: &[u8]) {
    if let Some(part) = at.checked_add(source.len()).and_then(|end| target.get_mut(at..end)) {
        part.copy_from_slice(source);
    }
}

pub fn put16(target: &mut [u8], at: usize, value: u16) {
    put(target, at, &value.to_be_bytes());
}

pub fn put32(target: &mut [u8], at: usize, value: u32) {
    put(target, at, &value.to_be_bytes());
}

pub fn sub(bytes: &[u8], start: usize, end: usize) -> &[u8] {
    let end = end.min(bytes.len());
    bytes.get(start.min(end)..end).unwrap_or_default()
}

pub fn sum16(bytes: &[u8], seed: u64) -> u64 {
    let (pairs, remainder) = bytes.as_chunks::<U16_BYTES>();
    let tail = remainder.first().map_or(0, |last| u64::from(*last) << BYTE_BITS);
    let words = pairs.iter().map(|pair| u64::from(u16::from_be_bytes(*pair)));
    words.fold(seed, |sum, word| sum + word) + tail
}

pub fn fold(sum: u64) -> u16 {
    let mut folded = sum;
    while folded > WORD_MASK {
        folded = (folded & WORD_MASK) + (folded >> WORD_BITS);
    }
    !low16(folded)
}

pub fn pseudo_header_sum(source: u32, destination: u32, protocol: u8, length: usize) -> u64 {
    let words = |address: u32| u64::from(address >> WORD_BITS) + u64::from(address) % (WORD_MASK + 1);
    words(source) + words(destination) + u64::from(protocol) + widen(length)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn truncated(value: f64) -> u64 {
    if value.is_finite() && value >= 0.0 { value.trunc() as u64 } else { 0 }
}

pub fn widen(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

pub fn low8(value: u64) -> u8 {
    u8::try_from(value & BYTE_MASK).unwrap_or_default()
}

pub fn low16(value: u64) -> u16 {
    u16::try_from(value & WORD_MASK).unwrap_or_default()
}

pub fn low32(value: u64) -> u32 {
    u32::try_from(value & LOW_32).unwrap_or_default()
}

pub fn low_byte(value: i32) -> u8 {
    low8(u64::from(value.cast_unsigned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_big_endian_words_and_faults_outside_the_slice() {
        let bytes = [1, 2, 3, 4, 5];
        assert_eq!(be16(&bytes, 1), Ok(0x0203));
        assert_eq!(be32(&bytes, 1), Ok(0x0203_0405));
        assert_eq!(be32(&bytes, 2), Err(Fault::OutOfBounds));
        assert_eq!(be16(&bytes, usize::MAX), Err(Fault::OutOfBounds));
    }

    #[test]
    fn checksum_of_a_valid_ipv4_header_is_zero() {
        let header = [
            0x45, 0x00, 0x00, 0x73, 0x00, 0x00, 0x40, 0x00, 0x40, 0x11, 0xb8, 0x61, 0xc0, 0xa8, 0x00, 0x01,
            0xc0, 0xa8, 0x00, 0xc7,
        ];
        assert_eq!(fold(sum16(&header, 0)), 0);
    }

    #[test]
    fn an_odd_length_pads_the_last_byte_on_the_right() {
        assert_eq!(sum16(&[0x12, 0x34, 0x56], 0), 0x1234 + 0x5600);
    }

    #[test]
    fn sub_clamps_like_a_typed_array_subarray() {
        let bytes = [1, 2, 3];
        assert_eq!(sub(&bytes, 1, 99), [2, 3]);
        assert_eq!(sub(&bytes, 5, 2), []);
    }

    #[test]
    fn low_byte_wraps_negative_values() {
        assert_eq!(low_byte(-1), 0xff);
        assert_eq!(low_byte(0x1234), 0x34);
    }
}
