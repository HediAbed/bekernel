use host_core::HEADER_BYTES;

const SAMPLE_BYTES: usize = size_of::<i16>();

pub trait Samples {
    fn sample(&self, index: u32) -> i32;
    fn store_sample(&self, index: u32, value: i32);
}

fn sample_index(data_offset: usize, pair: usize) -> u32 {
    u32::try_from((HEADER_BYTES + data_offset) / SAMPLE_BYTES + pair).unwrap_or(u32::MAX)
}

pub fn write_samples(samples: &impl Samples, offset: usize, bytes: &[u8]) {
    for (pair, sample) in bytes.as_chunks::<SAMPLE_BYTES>().0.iter().enumerate() {
        samples.store_sample(sample_index(offset, pair), i32::from(i16::from_le_bytes(*sample)));
    }
}

pub fn read_samples(samples: &impl Samples, offset: usize, into: &mut [u8]) {
    for (pair, sample) in into.as_chunks_mut::<SAMPLE_BYTES>().0.iter_mut().enumerate() {
        let value = i16::try_from(samples.sample(sample_index(offset, pair))).unwrap_or_default();
        *sample = value.to_le_bytes();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use super::*;

    const OFFSET: usize = 8;

    fn first_sample() -> u32 {
        u32::try_from(HEADER_BYTES / SAMPLE_BYTES).unwrap()
    }

    const OFFSET_SAMPLES: u32 = 4;

    #[derive(Default)]
    struct Words(RefCell<HashMap<u32, i32>>);

    impl Samples for Words {
        fn sample(&self, index: u32) -> i32 {
            self.0.borrow().get(&index).copied().unwrap_or_default()
        }

        fn store_sample(&self, index: u32, value: i32) {
            self.0.borrow_mut().insert(index, value);
        }
    }

    fn bytes_of(samples: &[i16]) -> Vec<u8> {
        samples.iter().flat_map(|sample| sample.to_le_bytes()).collect()
    }

    #[test]
    fn bytes_become_signed_samples_placed_after_the_header_and_the_offset() {
        let words = Words::default();
        write_samples(&words, OFFSET, &bytes_of(&[1, -1, i16::MAX, i16::MIN]));
        let first = first_sample() + OFFSET_SAMPLES;
        let stored: Vec<i32> = (0..4).map(|pair| words.sample(first + pair)).collect();
        assert_eq!(stored, [1, -1, i32::from(i16::MAX), i32::from(i16::MIN)]);
    }

    #[test]
    fn samples_come_back_as_the_little_endian_bytes_they_were_written_as() {
        let words = Words::default();
        let written = bytes_of(&[300, -300, 0, 12345]);
        write_samples(&words, OFFSET, &written);
        let mut read = vec![0; written.len()];
        read_samples(&words, OFFSET, &mut read);
        assert_eq!(read, written);
    }

    #[test]
    fn a_trailing_odd_byte_is_left_alone_and_a_sample_out_of_range_reads_as_silence() {
        let words = Words::default();
        write_samples(&words, 0, &[1, 0, 9]);
        assert_eq!(words.sample(first_sample()), 1);
        assert_eq!(words.sample(first_sample() + 1), 0);
        words.store_sample(first_sample(), i32::MAX);
        let mut read = [7_u8; SAMPLE_BYTES];
        read_samples(&words, 0, &mut read);
        assert_eq!(read, [0, 0]);
    }
}
