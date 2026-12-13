use kwemu_state::field::low_word;

pub const SIZE_BYTE: u32 = 0;
pub const SIZE_HALF: u32 = 1;
pub const SIZE_WORD: u32 = 2;
pub const SIZE_DOUBLE: u32 = 3;
const BYTE_MASK: u32 = 0xff;
const HALF_MASK: u32 = 0xffff;
const HIGH_WORD_SHIFT: u32 = 32;
const POLYNOMIAL: u32 = 0xedb8_8320;
const POLYNOMIAL_CASTAGNOLI: u32 = 0x82f6_3b78;
const BYTE_STEPS: u32 = 8;
const HALF_STEPS: u32 = 16;
const WORD_STEPS: u32 = 32;
const TABLE_LENGTH: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Polynomial {
    Crc32,
    Castagnoli,
}

const fn columns(polynomial: u32, steps: u32) -> [u32; TABLE_LENGTH] {
    let mut table = [0; TABLE_LENGTH];
    let mut index = 0;
    while index < steps {
        let mut value = 1_u32.wrapping_shl(index);
        let mut step = 0;
        while step < steps {
            value = value.wrapping_shr(1) ^ (polynomial & 0_u32.wrapping_sub(value & 1));
            step = step.wrapping_add(1);
        }
        table[index as usize] = value;
        index = index.wrapping_add(1);
    }
    table
}

struct Tables {
    byte: [u32; TABLE_LENGTH],
    half: [u32; TABLE_LENGTH],
    word: [u32; TABLE_LENGTH],
}

const fn tables(polynomial: u32) -> Tables {
    Tables {
        byte: columns(polynomial, BYTE_STEPS),
        half: columns(polynomial, HALF_STEPS),
        word: columns(polynomial, WORD_STEPS),
    }
}

const CRC32: Tables = tables(POLYNOMIAL);
const CRC32C: Tables = tables(POLYNOMIAL_CASTAGNOLI);

fn steps(table: &[u32; TABLE_LENGTH], count: u32, x: u32) -> u32 {
    let mut result = if count == WORD_STEPS { 0 } else { x.wrapping_shr(count) };
    let mut index = 0;
    while index < count {
        result ^= table[index as usize] & 0_u32.wrapping_sub(x.wrapping_shr(index) & 1);
        index = index.wrapping_add(1);
    }
    result
}

#[must_use]
pub fn update(polynomial: Polynomial, accumulator: u32, value: u64, size: u32) -> u32 {
    let tables = match polynomial {
        Polynomial::Crc32 => &CRC32,
        Polynomial::Castagnoli => &CRC32C,
    };
    let low = low_word(value);
    match size {
        SIZE_BYTE => steps(&tables.byte, BYTE_STEPS, accumulator ^ (low & BYTE_MASK)),
        SIZE_HALF => steps(&tables.half, HALF_STEPS, accumulator ^ (low & HALF_MASK)),
        SIZE_WORD => steps(&tables.word, WORD_STEPS, accumulator ^ low),
        _ => {
            let first = steps(&tables.word, WORD_STEPS, accumulator ^ low);
            steps(&tables.word, WORD_STEPS, first ^ low_word(value.wrapping_shr(HIGH_WORD_SHIFT)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHECK_INPUT: [u8; 9] = *b"123456789";
    const CRC32_CHECK: u32 = 0xcbf4_3926;
    const CRC32C_CHECK: u32 = 0xe306_9283;
    const INVERT: u32 = u32::MAX;

    fn checksum(polynomial: Polynomial) -> u32 {
        let mut crc = INVERT;
        for byte in CHECK_INPUT {
            crc = update(polynomial, crc, u64::from(byte), SIZE_BYTE);
        }
        crc ^ INVERT
    }

    #[test]
    fn matches_the_published_check_values() {
        assert_eq!(checksum(Polynomial::Crc32), CRC32_CHECK);
        assert_eq!(checksum(Polynomial::Castagnoli), CRC32C_CHECK);
    }

    #[test]
    fn a_double_word_is_two_words_in_order() {
        let value = 0x0123_4567_89ab_cdef_u64;
        let first = update(Polynomial::Crc32, 0, value, SIZE_WORD);
        let expected = update(Polynomial::Crc32, first, value >> HIGH_WORD_SHIFT, SIZE_WORD);
        assert_eq!(update(Polynomial::Crc32, 0, value, SIZE_DOUBLE), expected);
    }
}
