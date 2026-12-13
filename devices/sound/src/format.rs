use crate::error::FormatError;

pub const MIN_RATE_HZ: u32 = 8_000;
pub const MAX_RATE_HZ: u32 = 48_000;
const UNSIGNED_8_CODE: u32 = 1;
const SIGNED_16_LITTLE_ENDIAN_CODE: u32 = 2;
const MONO_CHANNELS: usize = 1;
const STEREO_CHANNELS: usize = 2;
const UNSIGNED_8_BYTES: usize = 1;
const SIGNED_16_BYTES: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channels {
    Mono,
    Stereo,
}

impl Channels {
    const fn count(self) -> usize {
        match self {
            Self::Mono => MONO_CHANNELS,
            Self::Stereo => STEREO_CHANNELS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleKind {
    Unsigned8,
    Signed16,
}

impl SampleKind {
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Self::Unsigned8 => UNSIGNED_8_BYTES,
            Self::Signed16 => SIGNED_16_BYTES,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamFormat {
    pub rate: u32,
    pub channels: Channels,
    pub sample: SampleKind,
}

impl StreamFormat {
    pub fn from_alsa(rate: u32, channels: u32, code: u32) -> Result<Self, FormatError> {
        if !(MIN_RATE_HZ..=MAX_RATE_HZ).contains(&rate) {
            return Err(FormatError::Rate(rate));
        }
        let channels = match usize::try_from(channels) {
            Ok(MONO_CHANNELS) => Channels::Mono,
            Ok(STEREO_CHANNELS) => Channels::Stereo,
            _ => return Err(FormatError::Channels(channels)),
        };
        let sample = match code {
            UNSIGNED_8_CODE => SampleKind::Unsigned8,
            SIGNED_16_LITTLE_ENDIAN_CODE => SampleKind::Signed16,
            other => return Err(FormatError::Sample(other)),
        };
        Ok(Self { rate, channels, sample })
    }

    #[must_use]
    pub const fn frame_bytes(self) -> usize {
        self.sample.bytes() * self.channels.count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_what_the_card_offers() {
        let format = StreamFormat::from_alsa(44_100, 2, 2).unwrap();
        assert_eq!(
            format,
            StreamFormat { rate: 44_100, channels: Channels::Stereo, sample: SampleKind::Signed16 }
        );
        assert_eq!(format.frame_bytes(), 4);
        assert_eq!(StreamFormat::from_alsa(8_000, 1, 1).unwrap().frame_bytes(), 1);
    }

    #[test]
    fn takes_both_ends_of_the_rate_range_and_nothing_beyond() {
        assert!(StreamFormat::from_alsa(MIN_RATE_HZ, 1, 2).is_ok());
        assert!(StreamFormat::from_alsa(MAX_RATE_HZ, 1, 2).is_ok());
        assert_eq!(StreamFormat::from_alsa(MIN_RATE_HZ - 1, 1, 2), Err(FormatError::Rate(MIN_RATE_HZ - 1)));
        assert_eq!(StreamFormat::from_alsa(MAX_RATE_HZ + 1, 1, 2), Err(FormatError::Rate(MAX_RATE_HZ + 1)));
        assert_eq!(StreamFormat::from_alsa(0, 1, 2), Err(FormatError::Rate(0)));
    }

    #[test]
    fn refuses_other_channel_counts_and_sample_formats() {
        assert_eq!(StreamFormat::from_alsa(48_000, 0, 2), Err(FormatError::Channels(0)));
        assert_eq!(StreamFormat::from_alsa(48_000, 3, 2), Err(FormatError::Channels(3)));
        assert_eq!(StreamFormat::from_alsa(48_000, 2, 0), Err(FormatError::Sample(0)));
        assert_eq!(StreamFormat::from_alsa(48_000, 2, 10), Err(FormatError::Sample(10)));
    }
}
