use device_kit::Host;

use crate::error::{EventError, WriteError};
use crate::event::Event;
use crate::pcm::OUTPUT_RATE_HZ;
use crate::stream::Stream;

pub const MAX_WRITE_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Default)]
pub struct SoundDevice {
    enabled: bool,
    stream: Stream,
}

impl SoundDevice {
    #[must_use]
    pub fn new(enabled: bool) -> Self {
        Self { enabled, stream: Stream::default() }
    }

    #[must_use]
    pub const fn init(&self) -> Option<u32> {
        if self.enabled { Some(OUTPUT_RATE_HZ) } else { None }
    }

    pub fn event(&mut self, code: u32, rate: u32, channels: u32, format: u32) -> Result<(), EventError> {
        self.stream.apply(Event::parse(code, rate, channels, format)?);
        Ok(())
    }

    pub fn write(&mut self, host: &mut impl Host, address: u64, bytes: u64) -> Result<Vec<u8>, WriteError> {
        let length = usize::try_from(bytes)
            .ok()
            .filter(|length| *length <= MAX_WRITE_BYTES)
            .ok_or(WriteError::TooLong { bytes })?;
        if !self.stream.prepared() {
            return Err(WriteError::NotPrepared);
        }
        let mut pcm = vec![0; length];
        host.read_guest(address, &mut pcm)?;
        self.stream.convert(&pcm).ok_or(WriteError::NotPrepared)
    }

    #[must_use]
    pub fn delay_frames(&self, queued_output_frames: u32) -> u32 {
        let scaled =
            u64::from(queued_output_frames) * u64::from(self.stream.rate()) / u64::from(OUTPUT_RATE_HZ);
        u32::try_from(scaled).unwrap_or(u32::MAX)
    }

    #[must_use]
    pub fn rate(&self) -> u32 {
        self.stream.rate()
    }

    #[must_use]
    pub const fn playing(&self) -> bool {
        self.stream.playing()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use device_kit::GuestFault;
    use device_kit::fake::FakeHost;

    const STEREO_S16_48K: [u32; 3] = [48_000, 2, 2];
    const MONO_U8_8K: [u32; 3] = [8_000, 1, 1];
    const PCM_ADDRESS: u64 = 16;

    fn host_with(pcm: &[u8]) -> FakeHost {
        let mut host = FakeHost::with_memory(4096);
        host.write_guest(PCM_ADDRESS, pcm).unwrap();
        host
    }

    fn started(format: [u32; 3]) -> SoundDevice {
        let mut device = SoundDevice::new(true);
        device.event(1, 0, 0, 0).unwrap();
        device.event(2, format[0], format[1], format[2]).unwrap();
        device.event(3, 0, 0, 0).unwrap();
        device
    }

    #[test]
    fn offers_the_output_rate_only_when_enabled() {
        assert_eq!(SoundDevice::new(true).init(), Some(48_000));
        assert_eq!(SoundDevice::new(false).init(), None);
        assert_eq!(SoundDevice::default().init(), None);
    }

    #[test]
    fn tracks_the_stream_the_kernel_describes() {
        let device = started(MONO_U8_8K);
        assert_eq!((device.rate(), device.playing()), (8_000, true));
    }

    #[test]
    fn rejects_a_bad_event_and_keeps_the_stream_as_it_was() {
        let mut device = started(STEREO_S16_48K);
        assert_eq!(device.event(9, 0, 0, 0), Err(EventError::Unknown(9)));
        assert!(device.event(2, 48_000, 6, 2).is_err());
        assert_eq!((device.rate(), device.playing()), (48_000, true));
    }

    #[test]
    fn hands_back_the_guest_samples_for_a_stream_at_the_output_rate() {
        let mut device = started(STEREO_S16_48K);
        let mut host = host_with(&[1, 0, 2, 0, 3, 0, 4, 0]);
        assert_eq!(device.write(&mut host, PCM_ADDRESS, 8), Ok(vec![1, 0, 2, 0, 3, 0, 4, 0]));
    }

    #[test]
    fn upsamples_a_slow_stream_to_more_frames() {
        let mut device = started(MONO_U8_8K);
        let mut host = host_with(&[128; 100]);
        let converted = device.write(&mut host, PCM_ADDRESS, 100).unwrap();
        assert!(converted.len() / 4 >= 100 * 6 - 6);
    }

    #[test]
    fn ignores_a_trailing_partial_frame() {
        let mut device = started(STEREO_S16_48K);
        let mut host = host_with(&[1, 0, 2, 0, 9]);
        assert_eq!(device.write(&mut host, PCM_ADDRESS, 5), Ok(vec![1, 0, 2, 0]));
    }

    #[test]
    fn refuses_sound_before_a_format_is_set() {
        let mut device = SoundDevice::new(true);
        let mut host = host_with(&[0; 8]);
        assert_eq!(device.write(&mut host, PCM_ADDRESS, 8), Err(WriteError::NotPrepared));
    }

    #[test]
    fn refuses_an_address_the_guest_memory_does_not_hold() {
        let mut device = started(STEREO_S16_48K);
        let mut host = FakeHost::with_memory(64);
        assert_eq!(
            device.write(&mut host, 60, 8),
            Err(WriteError::Fault(GuestFault { address: 60, length: 8 }))
        );
        assert!(device.write(&mut host, u64::MAX, 4).is_err());
    }

    #[test]
    fn refuses_more_than_the_card_buffer_before_it_allocates() {
        let mut device = started(STEREO_S16_48K);
        let mut host = FakeHost::with_memory(64);
        let too_long = u64::try_from(MAX_WRITE_BYTES).unwrap() + 1;
        assert_eq!(device.write(&mut host, 0, too_long), Err(WriteError::TooLong { bytes: too_long }));
        assert!(device.write(&mut host, 0, u64::MAX).is_err());
    }

    #[test]
    fn scales_the_queue_to_the_rate_of_the_stream() {
        assert_eq!(started(STEREO_S16_48K).delay_frames(4800), 4800);
        assert_eq!(started(MONO_U8_8K).delay_frames(4800), 800);
        assert_eq!(SoundDevice::new(true).delay_frames(4800), 0);
        assert_eq!(started(STEREO_S16_48K).delay_frames(u32::MAX), u32::MAX);
    }
}
