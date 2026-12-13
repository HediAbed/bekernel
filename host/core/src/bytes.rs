#[must_use]
pub fn array_at<const LENGTH: usize>(bytes: &[u8], at: usize) -> [u8; LENGTH] {
    let mut array = [0; LENGTH];
    array.copy_from_slice(&bytes[at..at + LENGTH]);
    array
}

#[must_use]
pub fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(array_at(bytes, at))
}

#[must_use]
pub fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(array_at(bytes, at))
}

#[must_use]
pub fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(array_at(bytes, at))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_little_endian_numbers_at_an_offset() {
        let bytes = [9, 1, 0, 0, 0, 2, 0];
        assert_eq!(u32_at(&bytes, 1), 1);
        assert_eq!(u16_at(&bytes, 5), 2);
        assert_eq!(u64_at(&[0, 0, 0, 0, 0, 0, 0, 0, 7], 1), 7 << 56);
    }
}
