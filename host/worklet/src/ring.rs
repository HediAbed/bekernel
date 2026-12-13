use std::cell::RefCell;

use host_core::{PcmPlayer, RingMemory, SoundRingReader, Word};

use crate::abi;
use crate::samples::{Samples, read_samples, write_samples};

const SILENT_SAMPLE: f32 = 0.0;
const CHANNELS: usize = 2;

#[derive(Debug, Clone, Copy)]
struct ImportedRing;

fn word_index(word: Word) -> u32 {
    u32::try_from(word.index()).unwrap_or(u32::MAX)
}

impl Samples for ImportedRing {
    fn sample(&self, index: u32) -> i32 {
        abi::sample(index)
    }

    fn store_sample(&self, index: u32, value: i32) {
        abi::store_sample(index, value);
    }
}

impl RingMemory for ImportedRing {
    fn load(&self, word: Word) -> i32 {
        abi::load(word_index(word))
    }

    fn store(&self, word: Word, value: i32) {
        abi::store(word_index(word), value);
    }

    fn add(&self, word: Word, amount: i32) {
        abi::add(word_index(word), amount);
    }

    fn write_data(&self, offset: usize, bytes: &[u8]) {
        write_samples(self, offset, bytes);
    }

    fn read_data(&self, offset: usize, into: &mut [u8]) {
        read_samples(self, offset, into);
    }
}

thread_local! {
    static PLAYER: RefCell<PcmPlayer<ImportedRing>> =
        const { RefCell::new(PcmPlayer::new(SoundRingReader::new(ImportedRing))) };
    static OUTPUT: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
}

pub fn render_block(frames: usize) -> usize {
    OUTPUT.with_borrow_mut(|output| {
        output.clear();
        output.resize(frames * CHANNELS, SILENT_SAMPLE);
        let (left, right) = output.split_at_mut(frames);
        PLAYER.with_borrow_mut(|player| player.render(left, right));
        output.as_ptr().addr()
    })
}
