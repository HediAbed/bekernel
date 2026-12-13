use device_sound::FRAME_BYTES;
pub use device_sound::OUTPUT_RATE_HZ as SOUND_RING_RATE_HZ;

const RING_FRAME_BITS: u32 = 14;
pub const RING_FRAMES: usize = 1 << RING_FRAME_BITS;
pub const SAMPLES_PER_FRAME: usize = 2;
pub const WORD_BYTES: usize = size_of::<i32>();
pub(super) const HEADER_WORDS: usize = 16;
pub const HEADER_BYTES: usize = HEADER_WORDS * WORD_BYTES;
pub(super) const DATA_BYTES: usize = RING_FRAMES * FRAME_BYTES;
pub const RING_BYTES: usize = HEADER_BYTES + DATA_BYTES;
const FRAME_MASK: u32 = (1 << RING_FRAME_BITS) - 1;
const SAMPLE_BYTES: usize = size_of::<i16>();
const ATTACHED: i32 = 1;
const DETACHED: i32 = 0;
const ONE_EVENT: i32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Word {
    Head,
    Tail,
    Consumer,
    StreamRate,
    StreamPlaying,
    StreamStarts,
    Written,
    Dropped,
    Discarded,
    Active,
    Starved,
    Underruns,
}

impl Word {
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }
}

pub trait RingMemory {
    fn load(&self, word: Word) -> i32;
    fn store(&self, word: Word, value: i32);
    fn add(&self, word: Word, amount: i32);
    fn write_data(&self, offset: usize, bytes: &[u8]);
    fn read_data(&self, offset: usize, into: &mut [u8]);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoundRingStats {
    pub written: u64,
    pub dropped: u64,
    pub discarded: u64,
    pub active: u64,
    pub starved: u64,
    pub underruns: u64,
    pub stream_starts: u64,
    pub stream_rate: u32,
    pub stream_playing: bool,
    pub queued: usize,
}

fn count(word: i32) -> u64 {
    u64::from(word.cast_unsigned())
}

fn frames_word(frames: usize) -> i32 {
    i32::try_from(frames).unwrap_or(i32::MAX)
}

fn slot(position: i32) -> usize {
    usize::try_from(position.cast_unsigned() & FRAME_MASK).unwrap_or_default()
}

fn queued_frames(memory: &impl RingMemory) -> usize {
    let queued = memory.load(Word::Head).wrapping_sub(memory.load(Word::Tail));
    usize::try_from(queued).unwrap_or_default().min(RING_FRAMES)
}

fn stream_playing(memory: &impl RingMemory) -> bool {
    memory.load(Word::StreamPlaying) != 0
}

fn put(memory: &impl RingMemory, offset: usize, bytes: &[u8]) {
    if !bytes.is_empty() {
        memory.write_data(offset, bytes);
    }
}

#[derive(Debug, Clone)]
pub struct SoundRingWriter<M> {
    memory: M,
}

impl<M: RingMemory> SoundRingWriter<M> {
    #[must_use]
    pub const fn new(memory: M) -> Self {
        Self { memory }
    }

    pub fn describe_stream(&self, rate: u32, playing: bool) {
        let was_playing = stream_playing(&self.memory);
        self.memory.store(Word::StreamRate, rate.cast_signed());
        self.memory.store(Word::StreamPlaying, i32::from(playing));
        if playing && !was_playing {
            self.memory.add(Word::StreamStarts, ONE_EVENT);
        }
    }

    pub fn discard(&self) {
        self.memory.add(Word::Discarded, ONE_EVENT);
    }

    pub fn write(&self, pcm: &[u8]) -> usize {
        let frames = pcm.len() / FRAME_BYTES;
        let accepted = frames.min(RING_FRAMES - queued_frames(&self.memory));
        if accepted < frames {
            self.memory.add(Word::Dropped, frames_word(frames - accepted));
        }
        let head = self.memory.load(Word::Head);
        let start = slot(head);
        let first = accepted.min(RING_FRAMES - start);
        put(&self.memory, start * FRAME_BYTES, &pcm[..first * FRAME_BYTES]);
        put(&self.memory, 0, &pcm[first * FRAME_BYTES..accepted * FRAME_BYTES]);
        self.memory.add(Word::Written, frames_word(accepted));
        self.memory.store(Word::Head, head.wrapping_add(frames_word(accepted)));
        accepted
    }

    #[must_use]
    pub fn queued_frames(&self) -> usize {
        queued_frames(&self.memory)
    }

    #[must_use]
    pub fn consumer_attached(&self) -> bool {
        self.memory.load(Word::Consumer) == ATTACHED
    }
}

#[derive(Debug, Clone)]
pub struct SoundRingReader<M> {
    memory: M,
}

impl<M: RingMemory> SoundRingReader<M> {
    #[must_use]
    pub const fn new(memory: M) -> Self {
        Self { memory }
    }

    pub fn attach(&self) {
        self.memory.store(Word::Consumer, ATTACHED);
    }

    pub fn detach(&self) {
        self.memory.store(Word::Consumer, DETACHED);
    }

    #[must_use]
    pub fn queued_frames(&self) -> usize {
        queued_frames(&self.memory)
    }

    #[must_use]
    pub fn stream_playing(&self) -> bool {
        stream_playing(&self.memory)
    }

    pub fn peek_into(&self, into: &mut Vec<i16>, frames: usize) {
        let frames = frames.min(self.queued_frames());
        let start = slot(self.memory.load(Word::Tail));
        let first = frames.min(RING_FRAMES - start);
        let mut bytes = vec![0; frames * FRAME_BYTES];
        let (head, wrapped) = bytes.split_at_mut(first * FRAME_BYTES);
        self.memory.read_data(start * FRAME_BYTES, head);
        if !wrapped.is_empty() {
            self.memory.read_data(0, wrapped);
        }
        into.clear();
        into.extend(bytes.as_chunks::<SAMPLE_BYTES>().0.iter().map(|pair| i16::from_le_bytes(*pair)));
    }

    pub fn advance(&self, frames: usize) {
        let frames = frames.min(self.queued_frames());
        let tail = self.memory.load(Word::Tail);
        self.memory.store(Word::Tail, tail.wrapping_add(frames_word(frames)));
    }

    #[must_use]
    pub fn take(&self, max_frames: usize) -> Vec<i16> {
        let frames = max_frames.min(self.queued_frames());
        let mut taken = Vec::with_capacity(frames * SAMPLES_PER_FRAME);
        self.peek_into(&mut taken, frames);
        self.advance(frames);
        taken
    }

    pub fn record_active(&self, frames: usize) {
        self.memory.add(Word::Active, frames_word(frames));
    }

    pub fn record_starved(&self, frames: usize) {
        self.memory.add(Word::Starved, frames_word(frames));
    }

    pub fn record_underrun(&self) {
        self.memory.add(Word::Underruns, ONE_EVENT);
    }

    #[must_use]
    pub fn stats(&self) -> SoundRingStats {
        let read = |word| count(self.memory.load(word));
        SoundRingStats {
            written: read(Word::Written),
            dropped: read(Word::Dropped),
            discarded: read(Word::Discarded),
            active: read(Word::Active),
            starved: read(Word::Starved),
            underruns: read(Word::Underruns),
            stream_starts: read(Word::StreamStarts),
            stream_rate: self.memory.load(Word::StreamRate).cast_unsigned(),
            stream_playing: self.stream_playing(),
            queued: self.queued_frames(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::local::sound_ring;
    use super::*;

    const PCM_RATE: u32 = 44_100;
    const NEAR_THE_WRAP: i32 = i32::MAX - 2;

    fn numbered(first: i16, frames: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        for index in 0..frames {
            let value = first.wrapping_add(i16::try_from(index).unwrap());
            bytes.extend(value.to_le_bytes());
            bytes.extend((-value).to_le_bytes());
        }
        bytes
    }

    fn left(samples: &[i16]) -> Vec<i16> {
        samples.iter().step_by(SAMPLES_PER_FRAME).copied().collect()
    }

    #[test]
    fn the_header_has_the_layout_the_page_reads() {
        let words = [
            (Word::Head, 0),
            (Word::Tail, 1),
            (Word::Consumer, 2),
            (Word::StreamRate, 3),
            (Word::StreamPlaying, 4),
            (Word::StreamStarts, 5),
            (Word::Written, 6),
            (Word::Dropped, 7),
            (Word::Discarded, 8),
            (Word::Active, 9),
            (Word::Starved, 10),
            (Word::Underruns, 11),
        ];
        for (word, index) in words {
            assert_eq!(word.index(), index, "{word:?}");
        }
        assert_eq!(HEADER_BYTES, 64);
        assert_eq!(RING_FRAMES, 16384);
        assert_eq!(SOUND_RING_RATE_HZ, 48000);
    }

    #[test]
    fn the_writer_puts_the_bytes_before_the_head_that_publishes_them() {
        let (writer, reader) = sound_ring();
        assert_eq!(writer.write(&numbered(7, 2)), 2);
        assert_eq!(writer.memory.load(Word::Head), 2);
        let mut raw = [0; 2 * FRAME_BYTES];
        writer.memory.read_data(0, &mut raw);
        assert_eq!(raw, numbered(7, 2).as_slice());
        assert_eq!(reader.queued_frames(), 2);
    }

    #[test]
    fn frames_come_out_in_order_with_both_sides_together() {
        let (writer, reader) = sound_ring();
        writer.write(&numbered(1, 5));
        assert_eq!(reader.queued_frames(), 5);
        assert_eq!(reader.take(100), [1, -1, 2, -2, 3, -3, 4, -4, 5, -5]);
        assert_eq!(reader.queued_frames(), 0);
    }

    #[test]
    fn frames_stay_intact_when_they_run_past_the_end_of_the_ring() {
        let (writer, reader) = sound_ring();
        let lead = RING_FRAMES - 3;
        writer.write(&numbered(0, lead));
        reader.advance(lead);
        writer.write(&numbered(1000, 10));
        assert_eq!(left(&reader.take(10)), (1000..1010).collect::<Vec<_>>());
    }

    #[test]
    fn the_counters_stay_right_after_the_ring_wraps_many_times() {
        let (writer, reader) = sound_ring();
        let chunk = 5000;
        for round in 0..40_i16 {
            let first = round % 6 * 100;
            writer.write(&numbered(first, chunk));
            assert_eq!(reader.take(chunk)[0], first, "round {round}");
        }
        assert_eq!(reader.queued_frames(), 0);
        assert_eq!(reader.stats().written, 40 * 5000);
    }

    #[test]
    fn the_positions_may_wrap_around_the_thirty_two_bit_range() {
        let (writer, reader) = sound_ring();
        writer.memory.store(Word::Head, NEAR_THE_WRAP);
        writer.memory.store(Word::Tail, NEAR_THE_WRAP);
        writer.write(&numbered(40, 10));
        assert_eq!(reader.queued_frames(), 10);
        assert_eq!(left(&reader.take(10)), (40..50).collect::<Vec<_>>());
        assert_eq!(reader.queued_frames(), 0);
        assert!(writer.memory.load(Word::Head) < 0);
    }

    #[test]
    fn a_full_ring_takes_what_fits_and_counts_the_frames_it_drops() {
        let (writer, reader) = sound_ring();
        assert_eq!(writer.write(&numbered(0, RING_FRAMES + 100)), RING_FRAMES);
        assert_eq!(writer.write(&numbered(0, 5)), 0);
        let stats = reader.stats();
        assert_eq!((stats.written, stats.dropped), (RING_FRAMES as u64, 105));
        assert_eq!(reader.take(1)[0], 0);
    }

    #[test]
    fn a_ring_that_was_emptied_takes_frames_again() {
        let (writer, reader) = sound_ring();
        writer.write(&numbered(0, RING_FRAMES));
        reader.advance(RING_FRAMES);
        assert_eq!(writer.write(&numbered(5, 1)), 1);
        assert_eq!(reader.take(1), [5, -5]);
    }

    #[test]
    fn bytes_that_do_not_make_a_whole_frame_are_ignored() {
        let (writer, reader) = sound_ring();
        assert_eq!(writer.write(&numbered(3, 2)[..2 * FRAME_BYTES - 1]), 1);
        assert_eq!(reader.queued_frames(), 1);
        assert_eq!(writer.write(&[0; FRAME_BYTES - 1]), 0);
    }

    #[test]
    fn peeking_leaves_the_frames_queued_until_the_reader_advances() {
        let (writer, reader) = sound_ring();
        writer.write(&numbered(10, 4));
        let mut seen = Vec::new();
        reader.peek_into(&mut seen, 3);
        assert_eq!(left(&seen), [10, 11, 12]);
        assert_eq!(reader.queued_frames(), 4);
        reader.advance(2);
        assert_eq!(left(&reader.take(10)), [12, 13]);
    }

    #[test]
    fn the_reader_cannot_go_past_what_is_queued() {
        let (writer, reader) = sound_ring();
        writer.write(&numbered(1, 2));
        let mut seen = vec![9; 8];
        reader.peek_into(&mut seen, 100);
        assert_eq!(seen.len(), 2 * SAMPLES_PER_FRAME);
        reader.advance(100);
        assert_eq!(reader.queued_frames(), 0);
    }

    #[test]
    fn the_writer_sees_whether_a_consumer_is_attached() {
        let (writer, reader) = sound_ring();
        assert!(!writer.consumer_attached());
        reader.attach();
        assert!(writer.consumer_attached());
        reader.detach();
        assert!(!writer.consumer_attached());
    }

    #[test]
    fn a_stream_start_is_counted_only_on_the_change_to_playing() {
        let (writer, reader) = sound_ring();
        writer.describe_stream(PCM_RATE, false);
        writer.describe_stream(PCM_RATE, true);
        writer.describe_stream(PCM_RATE, true);
        writer.describe_stream(PCM_RATE, false);
        writer.describe_stream(8_000, true);
        let stats = reader.stats();
        assert_eq!((stats.stream_starts, stats.stream_rate, stats.stream_playing), (2, 8_000, true));
    }

    #[test]
    fn the_reader_keeps_its_own_counters() {
        let (writer, reader) = sound_ring();
        writer.discard();
        reader.record_active(30);
        reader.record_starved(4);
        reader.record_underrun();
        let stats = reader.stats();
        assert_eq!((stats.discarded, stats.active, stats.starved, stats.underruns), (1, 30, 4, 1));
    }
}
