pub const WORD_BYTES: usize = 4;
pub const WIDE_WORD_BYTES: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the length is not a multiple of the word size")]
pub struct Ragged;

fn whole<const WIDTH: usize>(bytes: &[u8]) -> Result<&[[u8; WIDTH]], Ragged> {
    let (chunks, rest) = bytes.as_chunks::<WIDTH>();
    if rest.is_empty() { Ok(chunks) } else { Err(Ragged) }
}

pub fn words_u32(bytes: &[u8]) -> Result<impl ExactSizeIterator<Item = u32> + '_, Ragged> {
    whole::<WORD_BYTES>(bytes).map(|chunks| chunks.iter().map(|chunk| u32::from_le_bytes(*chunk)))
}

pub fn words_f64(bytes: &[u8]) -> Result<impl ExactSizeIterator<Item = f64> + '_, Ragged> {
    whole::<WIDE_WORD_BYTES>(bytes).map(|chunks| chunks.iter().map(|chunk| f64::from_le_bytes(*chunk)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_little_endian_words_of_each_kind() {
        let bytes = [1, 0, 0, 0, 0xff, 0xff, 0xff, 0xff];
        assert_eq!(words_u32(&bytes).unwrap().collect::<Vec<_>>(), [1, u32::MAX]);
        assert_eq!(words_f64(&1.5_f64.to_le_bytes()).unwrap().collect::<Vec<_>>(), [1.5]);
    }

    #[test]
    fn refuses_bytes_that_stop_inside_a_word() {
        assert_eq!(words_u32(&[0; 5]).err(), Some(Ragged));
        assert_eq!(words_f64(&[0; 4]).err(), Some(Ragged));
    }

    #[test]
    fn no_bytes_are_no_words() {
        assert_eq!(words_u32(&[]).unwrap().len(), 0);
    }
}
