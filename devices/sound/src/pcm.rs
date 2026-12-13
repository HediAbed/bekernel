use crate::format::{Channels, SampleKind, StreamFormat};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Frame {
    pub left: i16,
    pub right: i16,
}

pub const OUTPUT_RATE_HZ: u32 = 48_000;
pub const FRAME_BYTES: usize = size_of::<Frame>();
const UNSIGNED_8_CENTER: i16 = 128;
const UNSIGNED_8_TO_SIGNED_16_SHIFT: u32 = 8;

fn unsigned_8(byte: u8) -> i16 {
    (i16::from(byte) - UNSIGNED_8_CENTER) << UNSIGNED_8_TO_SIGNED_16_SHIFT
}

fn signed_16(bytes: &[u8]) -> i16 {
    i16::from_le_bytes([bytes[0], bytes[1]])
}

fn sample(kind: SampleKind, bytes: &[u8]) -> i16 {
    match kind {
        SampleKind::Unsigned8 => unsigned_8(bytes[0]),
        SampleKind::Signed16 => signed_16(bytes),
    }
}

fn frame(format: StreamFormat, bytes: &[u8]) -> Frame {
    let width = format.sample.bytes();
    let left = sample(format.sample, bytes);
    let right = match format.channels {
        Channels::Mono => left,
        Channels::Stereo => sample(format.sample, &bytes[width..]),
    };
    Frame { left, right }
}

#[must_use]
pub fn decode(format: StreamFormat, bytes: &[u8]) -> Vec<Frame> {
    bytes.chunks_exact(format.frame_bytes()).map(|chunk| frame(format, chunk)).collect()
}

#[must_use]
pub fn encode(frames: &[Frame]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(frames.len() * FRAME_BYTES);
    for frame in frames {
        bytes.extend_from_slice(&frame.left.to_le_bytes());
        bytes.extend_from_slice(&frame.right.to_le_bytes());
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONO_U8: StreamFormat =
        StreamFormat { rate: 8_000, channels: Channels::Mono, sample: SampleKind::Unsigned8 };
    const STEREO_S16: StreamFormat =
        StreamFormat { rate: 48_000, channels: Channels::Stereo, sample: SampleKind::Signed16 };
    const MONO_S16: StreamFormat =
        StreamFormat { rate: 48_000, channels: Channels::Mono, sample: SampleKind::Signed16 };

    #[test]
    fn centres_unsigned_bytes_and_widens_them_to_sixteen_bits() {
        let frames = decode(MONO_U8, &[0, 128, 255]);
        assert_eq!(
            frames,
            [
                Frame { left: -32_768, right: -32_768 },
                Frame::default(),
                Frame { left: 32_512, right: 32_512 }
            ]
        );
    }

    #[test]
    fn copies_a_mono_sample_to_both_sides() {
        let frames = decode(MONO_S16, &[0x34, 0x12, 0x00, 0x80]);
        assert_eq!(
            frames,
            [Frame { left: 0x1234, right: 0x1234 }, Frame { left: i16::MIN, right: i16::MIN }]
        );
    }

    #[test]
    fn keeps_the_two_sides_of_a_stereo_frame_apart() {
        let frames = decode(STEREO_S16, &[0x01, 0x00, 0xff, 0xff]);
        assert_eq!(frames, [Frame { left: 1, right: -1 }]);
    }

    #[test]
    fn drops_a_trailing_partial_frame() {
        assert_eq!(decode(STEREO_S16, &[1, 0, 2, 0, 3, 0]).len(), 1);
        assert_eq!(decode(STEREO_S16, &[1, 0, 2]).len(), 0);
    }

    #[test]
    fn writes_frames_as_little_endian_pairs() {
        let bytes = encode(&[Frame { left: 0x0102, right: -2 }]);
        assert_eq!(bytes, [0x02, 0x01, 0xfe, 0xff]);
        assert_eq!(bytes.len(), FRAME_BYTES);
    }
}
