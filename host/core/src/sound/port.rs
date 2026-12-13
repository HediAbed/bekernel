use device_kit::Host;
use device_kit::errno::ENODEV;
use device_sound::SoundDevice;

use super::ring::{RingMemory, SoundRingWriter};

const NOTHING_QUEUED: i64 = 0;

#[derive(Debug)]
pub struct SoundPort<M> {
    device: SoundDevice,
    ring: Option<SoundRingWriter<M>>,
}

impl<M> Default for SoundPort<M> {
    fn default() -> Self {
        Self { device: SoundDevice::new(false), ring: None }
    }
}

impl<M: RingMemory> SoundPort<M> {
    #[must_use]
    pub fn new(ring: SoundRingWriter<M>) -> Self {
        Self { device: SoundDevice::new(true), ring: Some(ring) }
    }

    #[must_use]
    pub fn init(&self) -> i64 {
        self.device.init().map_or(-ENODEV, i64::from)
    }

    pub fn event(&mut self, code: u32, rate: u32, channels: u32, format: u32) {
        if self.device.event(code, rate, channels, format).is_err() {
            return;
        }
        if let Some(ring) = &self.ring {
            ring.describe_stream(self.device.rate(), self.device.playing());
        }
    }

    pub fn write(&mut self, host: &mut impl Host, address: u64, bytes: u64) -> i64 {
        let Some(ring) = &self.ring else { return NOTHING_QUEUED };
        if !ring.consumer_attached() {
            ring.discard();
            return NOTHING_QUEUED;
        }
        let Ok(pcm) = self.device.write(host, address, bytes) else { return NOTHING_QUEUED };
        ring.write(&pcm);
        let queued = u32::try_from(ring.queued_frames()).unwrap_or(u32::MAX);
        i64::from(self.device.delay_frames(queued))
    }
}

#[cfg(test)]
mod tests {
    use device_kit::fake::FakeHost;

    use super::super::local::{SoundReader, sound_ring};
    use super::super::ring::{RING_FRAMES, SOUND_RING_RATE_HZ};
    use super::*;

    const EVENT_OPEN: u32 = 1;
    const EVENT_PREPARE: u32 = 2;
    const EVENT_START: u32 = 3;
    const EVENT_STOP: u32 = 4;
    const EVENT_CLOSE: u32 = 0;
    const FORMAT_U8: u32 = 1;
    const FORMAT_S16: u32 = 2;
    const STEREO: u32 = 2;
    const MONO: u32 = 1;
    const PCM_AT: u64 = 64;
    const MEMORY_BYTES: usize = 1 << 17;

    fn machine(attached: bool) -> (SoundPort<super::super::local::LocalRing>, SoundReader, FakeHost) {
        let (writer, reader) = sound_ring();
        if attached {
            reader.attach();
        }
        (SoundPort::new(writer), reader, FakeHost::with_memory(MEMORY_BYTES))
    }

    fn prepare(port: &mut SoundPort<super::super::local::LocalRing>, rate: u32, channels: u32, format: u32) {
        port.event(EVENT_OPEN, 0, 0, 0);
        port.event(EVENT_PREPARE, rate, channels, format);
        port.event(EVENT_START, 0, 0, 0);
    }

    fn play(port: &mut SoundPort<super::super::local::LocalRing>, host: &mut FakeHost, bytes: &[u8]) -> i64 {
        let at = usize::try_from(PCM_AT).unwrap();
        host.memory[at..at + bytes.len()].copy_from_slice(bytes);
        port.write(host, PCM_AT, u64::try_from(bytes.len()).unwrap())
    }

    fn stereo_sixteen(frames: &[[i16; 2]]) -> Vec<u8> {
        frames.iter().flatten().flat_map(|sample| sample.to_le_bytes()).collect()
    }

    #[test]
    fn offers_the_output_rate_when_it_has_a_ring_and_no_card_when_it_has_none() {
        let (port, _, _) = machine(true);
        assert_eq!(port.init(), i64::from(SOUND_RING_RATE_HZ));
        assert_eq!(SoundPort::<super::super::local::LocalRing>::default().init(), -ENODEV);
    }

    #[test]
    fn follows_the_stream_the_kernel_describes() {
        let (mut port, reader, _) = machine(true);
        prepare(&mut port, 44_100, STEREO, FORMAT_S16);
        let stats = reader.stats();
        assert_eq!((stats.stream_rate, stats.stream_playing, stats.stream_starts), (44_100, true, 1));
        port.event(EVENT_STOP, 1, 0, 0);
        assert!(!reader.stream_playing());
        port.event(EVENT_CLOSE, 0, 0, 0);
        assert_eq!(reader.stats().stream_rate, 0);
    }

    #[test]
    fn refuses_a_bad_format_and_an_unknown_event_and_keeps_the_stream() {
        let (mut port, reader, _) = machine(true);
        port.event(EVENT_OPEN, 0, 0, 0);
        port.event(EVENT_PREPARE, 7_999, STEREO, FORMAT_S16);
        port.event(EVENT_PREPARE, 48_000, 3, FORMAT_S16);
        port.event(EVENT_PREPARE, 48_000, STEREO, 99);
        assert_eq!(reader.stats().stream_rate, 0);
        prepare(&mut port, 48_000, STEREO, FORMAT_S16);
        port.event(99, 0, 0, 0);
        assert_eq!(reader.stats().stream_rate, 48_000);
    }

    #[test]
    fn passes_stereo_sixteen_bit_sound_at_the_output_rate_through_unchanged() {
        let (mut port, reader, mut host) = machine(true);
        prepare(&mut port, SOUND_RING_RATE_HZ, STEREO, FORMAT_S16);
        play(&mut port, &mut host, &stereo_sixteen(&[[100, -100], [200, -200], [300, -300]]));
        assert_eq!(reader.take(10), [100, -100, 200, -200, 300, -300]);
    }

    #[test]
    fn widens_unsigned_eight_bit_mono_sound_to_stereo_sixteen_bit() {
        let (mut port, reader, mut host) = machine(true);
        prepare(&mut port, SOUND_RING_RATE_HZ, MONO, FORMAT_U8);
        play(&mut port, &mut host, &[128, 255, 0]);
        assert_eq!(reader.take(10), [0, 0, 32512, 32512, -32768, -32768]);
    }

    #[test]
    fn answers_with_the_frames_still_queued_counted_at_the_rate_of_the_stream() {
        let (mut port, _, mut host) = machine(true);
        prepare(&mut port, SOUND_RING_RATE_HZ / 2, STEREO, FORMAT_S16);
        let queued = play(&mut port, &mut host, &stereo_sixteen(&[[1, 1]; 480]));
        assert!((470..=481).contains(&queued), "{queued}");
    }

    #[test]
    fn makes_frames_of_a_slower_stream_to_reach_the_output_rate() {
        let (mut port, reader, mut host) = machine(true);
        prepare(&mut port, SOUND_RING_RATE_HZ / 4, STEREO, FORMAT_S16);
        let frames: Vec<[i16; 2]> = (0..100).map(|index| [index * 10, index * 10]).collect();
        play(&mut port, &mut host, &stereo_sixteen(&frames));
        let made = reader.take(1000).len() / 2;
        assert!((395..=401).contains(&made), "{made}");
    }

    #[test]
    fn drops_the_sound_while_nothing_listens_and_says_so() {
        let (mut port, reader, mut host) = machine(false);
        prepare(&mut port, SOUND_RING_RATE_HZ, STEREO, FORMAT_S16);
        assert_eq!(play(&mut port, &mut host, &stereo_sixteen(&[[1, 1]])), NOTHING_QUEUED);
        assert_eq!(reader.stats().discarded, 1);
        assert_eq!(reader.queued_frames(), 0);
    }

    #[test]
    fn without_a_ring_nothing_is_queued_and_events_change_nothing() {
        let mut port = SoundPort::<super::super::local::LocalRing>::default();
        let mut host = FakeHost::with_memory(MEMORY_BYTES);
        prepare(&mut port, SOUND_RING_RATE_HZ, STEREO, FORMAT_S16);
        assert_eq!(play(&mut port, &mut host, &stereo_sixteen(&[[1, 1]])), NOTHING_QUEUED);
    }

    #[test]
    fn refuses_sound_before_a_format_is_set() {
        let (mut port, reader, mut host) = machine(true);
        assert_eq!(play(&mut port, &mut host, &stereo_sixteen(&[[1, 1]])), NOTHING_QUEUED);
        assert_eq!(reader.queued_frames(), 0);
    }

    #[test]
    fn does_not_read_guest_memory_it_does_not_have() {
        let (mut port, reader, mut host) = machine(true);
        prepare(&mut port, SOUND_RING_RATE_HZ, STEREO, FORMAT_S16);
        let size = u64::try_from(MEMORY_BYTES).unwrap();
        assert_eq!(port.write(&mut host, size - 4, 16), NOTHING_QUEUED);
        assert_eq!(port.write(&mut host, u64::MAX, 16), NOTHING_QUEUED);
        assert_eq!(port.write(&mut host, 1 << 63, 16), NOTHING_QUEUED);
        assert_eq!(port.write(&mut host, 0, 1 << 40), NOTHING_QUEUED);
        assert_eq!(reader.queued_frames(), 0);
    }

    #[test]
    fn drops_what_does_not_fit_in_the_ring_and_goes_on() {
        let (mut port, reader, mut host) = machine(true);
        prepare(&mut port, SOUND_RING_RATE_HZ, STEREO, FORMAT_S16);
        let chunk = vec![0; 4096 * 4];
        for _ in 0..(RING_FRAMES / 4096 + 2) {
            play(&mut port, &mut host, &chunk);
        }
        assert_eq!(reader.queued_frames(), RING_FRAMES);
        assert_eq!(reader.stats().dropped, 8192);
        reader.advance(RING_FRAMES);
        play(&mut port, &mut host, &stereo_sixteen(&[[5, 5]]));
        assert_eq!(reader.take(1), [5, 5]);
    }
}
