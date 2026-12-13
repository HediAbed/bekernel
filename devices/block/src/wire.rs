const U32_BYTES: usize = size_of::<u32>();
const U64_BYTES: usize = size_of::<u64>();

pub fn u32_at(bytes: &[u8], at: usize) -> u32 {
    let mut word = [0; U32_BYTES];
    word.copy_from_slice(&bytes[at..at + U32_BYTES]);
    u32::from_le_bytes(word)
}

pub fn u64_at(bytes: &[u8], at: usize) -> u64 {
    let mut word = [0; U64_BYTES];
    word.copy_from_slice(&bytes[at..at + U64_BYTES]);
    u64::from_le_bytes(word)
}

pub fn put_u32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + U32_BYTES].copy_from_slice(&value.to_le_bytes());
}

pub fn put_u64(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + U64_BYTES].copy_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUFFER_BYTES: usize = 16;
    const SECOND_WORD: usize = 4;
    const WIDE_AT: usize = 8;
    const WIDE: u64 = 0x0102_0304_0506_0708;
    const NARROW: u32 = 0xa1b2_c3d4;

    #[test]
    fn reads_what_it_wrote_at_the_same_place() {
        let mut bytes = [0; BUFFER_BYTES];
        put_u32(&mut bytes, SECOND_WORD, NARROW);
        put_u64(&mut bytes, WIDE_AT, WIDE);
        assert_eq!(u32_at(&bytes, SECOND_WORD), NARROW);
        assert_eq!(u64_at(&bytes, WIDE_AT), WIDE);
        assert_eq!(u32_at(&bytes, 0), 0);
    }

    #[test]
    fn lays_numbers_out_little_endian() {
        let mut bytes = [0; BUFFER_BYTES];
        put_u32(&mut bytes, 0, NARROW);
        assert_eq!(bytes[..SECOND_WORD], [0xd4, 0xc3, 0xb2, 0xa1]);
    }
}
