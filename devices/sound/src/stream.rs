use crate::event::Event;
use crate::format::StreamFormat;
use crate::pcm::{decode, encode};
use crate::resample::Resampler;

const NO_RATE: u32 = 0;

#[derive(Debug, Clone)]
struct Prepared {
    format: StreamFormat,
    resampler: Resampler,
}

#[derive(Debug, Clone, Default)]
pub struct Stream {
    prepared: Option<Prepared>,
    playing: bool,
}

impl Stream {
    pub fn apply(&mut self, event: Event) {
        match event {
            Event::Open | Event::Close => {
                self.prepared = None;
                self.playing = false;
            }
            Event::Prepare(format) => {
                self.prepared = Some(Prepared { format, resampler: Resampler::new(format.rate) });
                self.playing = false;
            }
            Event::Start => self.playing = self.prepared.is_some(),
            Event::Stop { .. } => self.playing = false,
        }
    }

    #[must_use]
    pub const fn prepared(&self) -> bool {
        self.prepared.is_some()
    }

    #[must_use]
    pub fn rate(&self) -> u32 {
        self.prepared.as_ref().map_or(NO_RATE, |prepared| prepared.format.rate)
    }

    #[must_use]
    pub const fn playing(&self) -> bool {
        self.playing
    }

    pub fn convert(&mut self, pcm: &[u8]) -> Option<Vec<u8>> {
        let prepared = self.prepared.as_mut()?;
        let frames = decode(prepared.format, pcm);
        Some(encode(&prepared.resampler.process(&frames)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{Channels, SampleKind};

    const STEREO_48K: StreamFormat =
        StreamFormat { rate: 48_000, channels: Channels::Stereo, sample: SampleKind::Signed16 };
    const MONO_24K: StreamFormat =
        StreamFormat { rate: 24_000, channels: Channels::Mono, sample: SampleKind::Signed16 };

    fn prepared(format: StreamFormat) -> Stream {
        let mut stream = Stream::default();
        stream.apply(Event::Open);
        stream.apply(Event::Prepare(format));
        stream
    }

    #[test]
    fn knows_nothing_until_a_format_is_set() {
        let mut stream = Stream::default();
        stream.apply(Event::Open);
        assert_eq!(stream.rate(), 0);
        assert!(stream.convert(&[0; 4]).is_none());
        stream.apply(Event::Start);
        assert!(!stream.playing());
    }

    #[test]
    fn plays_from_start_to_stop_and_keeps_its_format_for_the_next_start() {
        let mut stream = prepared(STEREO_48K);
        stream.apply(Event::Start);
        assert!(stream.playing());
        assert_eq!(stream.rate(), 48_000);
        stream.apply(Event::Stop { drained: false });
        assert!(!stream.playing());
        assert_eq!(stream.rate(), 48_000);
        stream.apply(Event::Start);
        assert!(stream.playing());
    }

    #[test]
    fn a_new_prepare_stops_the_stream_and_changes_the_rate() {
        let mut stream = prepared(STEREO_48K);
        stream.apply(Event::Start);
        stream.apply(Event::Prepare(MONO_24K));
        assert!(!stream.playing());
        assert_eq!(stream.rate(), 24_000);
    }

    #[test]
    fn close_forgets_the_format() {
        let mut stream = prepared(STEREO_48K);
        stream.apply(Event::Start);
        stream.apply(Event::Close);
        assert!(!stream.playing());
        assert_eq!(stream.rate(), 0);
        assert!(stream.convert(&[0; 4]).is_none());
    }

    #[test]
    fn converts_to_stereo_sixteen_bit_at_the_output_rate() {
        let mut stream = prepared(MONO_24K);
        let converted = stream.convert(&[0x10, 0x00, 0x20, 0x00, 0x30, 0x00]).unwrap();
        assert_eq!(converted.len() % 4, 0);
        assert_eq!(&converted[..4], &[0x10, 0x00, 0x10, 0x00]);
        assert!(converted.len() >= 4 * 4);
    }

    #[test]
    fn a_new_prepare_starts_the_resampler_afresh() {
        let mut stream = prepared(MONO_24K);
        let first = stream.convert(&[0x10, 0x00, 0x20, 0x00]).unwrap();
        stream.apply(Event::Prepare(MONO_24K));
        let again = stream.convert(&[0x10, 0x00, 0x20, 0x00]).unwrap();
        assert_eq!(first, again);
    }
}
