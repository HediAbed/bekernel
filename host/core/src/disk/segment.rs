#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    pub address: u64,
    pub length: usize,
}

impl Segment {
    #[must_use]
    pub fn from_request(segment: &device_block::Segment) -> Self {
        Self { address: segment.address, length: usize::try_from(segment.length).unwrap_or(usize::MAX) }
    }
}

#[must_use]
pub fn total_length(segments: &[Segment]) -> u64 {
    segments.iter().map(|segment| segment.length as u64).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_up_the_lengths_of_a_request() {
        let segments = [Segment { address: 8, length: 512 }, Segment { address: 4096, length: 1024 }];
        assert_eq!(total_length(&segments), 1536);
        assert_eq!(total_length(&[]), 0);
    }

    #[test]
    fn a_length_that_does_not_fit_a_pointer_is_clamped_not_wrapped() {
        let request = device_block::Segment { address: 0, length: u64::MAX };
        assert_eq!(Segment::from_request(&request).length, usize::MAX);
    }
}
