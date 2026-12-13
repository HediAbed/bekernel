const CRC_POLYNOMIAL: u32 = 0xedb8_8320;
const CRC_TABLE_ENTRIES: u32 = 256;
const CRC_BITS: u32 = 8;
const CRC_INITIAL: u32 = 0xffff_ffff;
const CRC_FINAL_XOR: u32 = 0xffff_ffff;
const LOW_BYTE_MASK: u32 = 0xff;

static CRC_TABLE: [u32; CRC_TABLE_ENTRIES as usize] = crc_table();

const fn crc_table() -> [u32; CRC_TABLE_ENTRIES as usize] {
    let mut table = [0; CRC_TABLE_ENTRIES as usize];
    let mut index = 0;
    while index < CRC_TABLE_ENTRIES {
        let mut value = index;
        let mut bit = 0;
        while bit < CRC_BITS {
            value = if value & 1 == 1 { (value >> 1) ^ CRC_POLYNOMIAL } else { value >> 1 };
            bit += 1;
        }
        table[index as usize] = value;
        index += 1;
    }
    table
}

#[must_use]
pub fn crc32(bytes: &[u8]) -> u32 {
    let state = bytes.iter().fold(CRC_INITIAL, |state, byte| {
        let index = ((state ^ u32::from(*byte)) & LOW_BYTE_MASK) as usize;
        CRC_TABLE[index] ^ (state >> CRC_BITS)
    });
    state ^ CRC_FINAL_XOR
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_published_check_value_of_the_algorithm() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32(&[]), 0);
    }
}
