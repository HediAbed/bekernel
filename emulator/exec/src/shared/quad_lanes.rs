use kwemu_state::field::low_double;

pub const HALF_COUNT: usize = 2;
pub const WORD_COUNT: usize = 4;
pub const BYTE_COUNT: usize = 16;

#[must_use]
pub const fn halves(value: u128) -> [u64; HALF_COUNT] {
    [low_double(value), low_double(value.wrapping_shr(u64::BITS))]
}

#[must_use]
pub fn from_halves(lanes: [u64; HALF_COUNT]) -> u128 {
    u128::from(lanes[0]) | (u128::from(lanes[1]) << u64::BITS)
}

#[must_use]
pub const fn to_bytes(lanes: [u64; HALF_COUNT]) -> [u8; BYTE_COUNT] {
    let [b0, b1, b2, b3, b4, b5, b6, b7] = lanes[0].to_le_bytes();
    let [b8, b9, b10, b11, b12, b13, b14, b15] = lanes[1].to_le_bytes();
    [b0, b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13, b14, b15]
}

#[must_use]
pub const fn from_bytes(bytes: [u8; BYTE_COUNT]) -> [u64; HALF_COUNT] {
    let [b0, b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13, b14, b15] = bytes;
    [u64::from_le_bytes([b0, b1, b2, b3, b4, b5, b6, b7]), u64::from_le_bytes([b8, b9, b10, b11, b12, b13, b14, b15])]
}

#[must_use]
pub const fn words(value: u128) -> [u32; WORD_COUNT] {
    let [b0, b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13, b14, b15] = value.to_le_bytes();
    [
        u32::from_le_bytes([b0, b1, b2, b3]),
        u32::from_le_bytes([b4, b5, b6, b7]),
        u32::from_le_bytes([b8, b9, b10, b11]),
        u32::from_le_bytes([b12, b13, b14, b15]),
    ]
}

#[must_use]
pub const fn from_words(lanes: [u32; WORD_COUNT]) -> u128 {
    let [first, second, third, fourth] = lanes;
    let [b0, b1, b2, b3] = first.to_le_bytes();
    let [b4, b5, b6, b7] = second.to_le_bytes();
    let [b8, b9, b10, b11] = third.to_le_bytes();
    let [b12, b13, b14, b15] = fourth.to_le_bytes();
    u128::from_le_bytes([b0, b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13, b14, b15])
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALUE: u128 = 0x0f0e_0d0c_0b0a_0908_0706_0504_0302_0100;

    #[test]
    fn lanes_are_little_endian_and_round_trip() {
        assert_eq!(halves(VALUE), [0x0706_0504_0302_0100, 0x0f0e_0d0c_0b0a_0908]);
        assert_eq!(words(VALUE), [0x0302_0100, 0x0706_0504, 0x0b0a_0908, 0x0f0e_0d0c]);
        assert_eq!(from_halves(halves(VALUE)), VALUE);
        assert_eq!(from_words(words(VALUE)), VALUE);
    }
}
