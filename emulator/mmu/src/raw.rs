#![expect(clippy::inline_always)]

use kwemu_state::field::{LOW_WORD_MASK, WORD_BITS, low_word};

use crate::types::{Block, Cpu, MemFront, Slot};

pub const WORDS_PER_HALF: usize = 2;
pub const WORDS_PER_SLOT: usize = 2 * WORDS_PER_HALF;

#[derive(Clone, Copy, Debug, Default)]
pub struct RawWords<'a> {
    slots: &'a [Slot],
    count: usize,
}

impl<'a> RawWords<'a> {
    #[must_use]
    pub fn new(slots: &'a [Slot], count: usize) -> Option<Self> {
        (slots.len() >= count.div_ceil(WORDS_PER_SLOT)).then_some(Self { slots, count })
    }

    #[inline(always)]
    #[must_use]
    pub const fn count(&self) -> usize {
        self.count
    }

    #[inline(always)]
    #[must_use]
    pub fn word(&self, index: usize) -> u32 {
        let Some(slot) = self.slots.get(index / WORDS_PER_SLOT) else {
            return 0;
        };
        let half = if index % WORDS_PER_SLOT < WORDS_PER_HALF { slot.lo } else { slot.hi };
        low_word(half >> (WORD_BITS * u32::from(!index.is_multiple_of(WORDS_PER_HALF))))
    }
}

#[inline(always)]
#[must_use]
pub fn raw_words_in<'a>(front: &MemFront, slots: &'a [Slot], block: &Block) -> Option<RawWords<'a>> {
    let first = front.op_index(u64::from(block.op)).checked_add(usize::from(block.n))?;
    let count = usize::from(block.ninsn);
    let end = first.checked_add(count.div_ceil(WORDS_PER_SLOT))?;
    RawWords::new(slots.get(first..end)?, count)
}

#[inline(always)]
#[must_use]
pub fn raw_words<'a>(cpu: &'a Cpu, block: &Block) -> Option<RawWords<'a>> {
    raw_words_in(&cpu.front, &cpu.ops.slots, block)
}

fn half_mut(slots: &mut [Slot], half: usize) -> Option<&mut u64> {
    let slot = slots.get_mut(half / WORDS_PER_HALF)?;
    Some(if half.is_multiple_of(WORDS_PER_HALF) { &mut slot.lo } else { &mut slot.hi })
}

pub fn store_raw_words(slots: &mut [Slot], words: &[u32]) {
    let mut word = 0;
    while word + 1 < words.len() {
        if let (Some(cell), Some(&low), Some(&high)) =
            (half_mut(slots, word / WORDS_PER_HALF), words.get(word), words.get(word + 1))
        {
            *cell = u64::from(low) | u64::from(high) << WORD_BITS;
        }
        word += WORDS_PER_HALF;
    }
    if let Some(&last) = words.get(word)
        && let Some(cell) = half_mut(slots, word / WORDS_PER_HALF)
    {
        *cell = (*cell & !LOW_WORD_MASK) | u64::from(last);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(words: &[u32]) -> [Slot; 4] {
        let mut slots = [Slot::default(); 4];
        store_raw_words(&mut slots, words);
        slots
    }

    #[test]
    fn words_come_back_in_the_order_they_were_stored() {
        let words =
            [0x1111_1111, 0x2222_2222, 0x3333_3333, 0x4444_4444, 0x5555_5555, 0x6666_6666, 0x7777_7777];
        let slots = stored(&words);
        let raw = RawWords::new(&slots, words.len()).unwrap();
        for (index, word) in words.iter().enumerate() {
            assert_eq!(raw.word(index), *word, "word {index}");
        }
    }

    #[test]
    fn an_odd_count_keeps_the_neighbouring_word() {
        let mut slots = [Slot { lo: u64::MAX, hi: u64::MAX }; 2];
        store_raw_words(&mut slots, &[1, 2, 3]);
        let raw = RawWords::new(&slots, 3).unwrap();
        assert_eq!((raw.word(0), raw.word(1), raw.word(2)), (1, 2, 3));
        assert_eq!(slots[0].hi >> WORD_BITS, u64::from(u32::MAX));
    }

    #[test]
    fn a_window_shorter_than_the_count_is_refused() {
        let slots = [Slot::default(); 1];
        assert!(RawWords::new(&slots, WORDS_PER_SLOT + 1).is_none());
        assert!(RawWords::new(&slots, WORDS_PER_SLOT).is_some());
    }
}
