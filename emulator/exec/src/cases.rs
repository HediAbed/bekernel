use kwemu_state::field::{REGISTER_WIDTH, WORD_BITS};

use crate::route::Group;

pub const WORD_MASK: u32 = u32::MAX;
pub const DEFAULT_STATES: u32 = 128;
pub const REDUCED_STATES: u32 = 16;

#[derive(Clone, Copy, Debug)]
pub struct Choice {
    pub low: u32,
    pub width: u32,
    pub values: &'static [u32],
}

impl Choice {
    #[must_use]
    pub const fn new(low: u32, width: u32, values: &'static [u32]) -> Self {
        Self { low, width, values }
    }

    #[must_use]
    pub const fn mask(self) -> u32 {
        WORD_MASK.wrapping_shr(WORD_BITS.wrapping_sub(self.width)).wrapping_shl(self.low)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Pattern {
    pub name: &'static str,
    pub mask: u32,
    pub value: u32,
    pub choices: &'static [Choice],
    pub states: u32,
}

impl Pattern {
    #[must_use]
    pub const fn new(name: &'static str, mask: u32, value: u32, choices: &'static [Choice]) -> Self {
        Self { name, mask, value, choices, states: DEFAULT_STATES }
    }

    #[must_use]
    pub const fn with_states(self, states: u32) -> Self {
        Self { states, ..self }
    }

    #[must_use]
    pub const fn structure_mask(&self) -> u32 {
        let mut chosen = 0;
        let mut index = 0;
        while index < self.choices.len() {
            chosen |= self.choices[index].mask();
            index = index.wrapping_add(1);
        }
        !(self.mask | chosen)
    }

    #[must_use]
    pub const fn choice_combinations(&self) -> u64 {
        let mut total = 1_u64;
        let mut index = 0;
        while index < self.choices.len() {
            total = total.wrapping_mul(self.choices[index].values.len() as u64);
            index = index.wrapping_add(1);
        }
        total
    }

    #[must_use]
    pub const fn word_count(&self) -> u64 {
        1_u64.wrapping_shl(self.structure_mask().count_ones()).wrapping_mul(self.choice_combinations())
    }

    #[must_use]
    pub fn word_at(&self, index: u64) -> u32 {
        let combinations = self.choice_combinations();
        let mut word = self.value | deposit(self.structure_mask(), index / combinations);
        let mut remainder = index % combinations;
        for choice in self.choices {
            let count = choice.values.len() as u64;
            let selected = choice.values[usize::try_from(remainder % count).unwrap_or_default()];
            remainder /= count;
            word = (word & !choice.mask()) | (selected.wrapping_shl(choice.low) & choice.mask());
        }
        word
    }
}

fn deposit(mask: u32, source: u64) -> u32 {
    let mut word = 0;
    let mut consumed = 0;
    for position in 0..WORD_BITS {
        if mask.wrapping_shr(position) & 1 != 0 {
            word |= u32::from(source.wrapping_shr(consumed) & 1 != 0).wrapping_shl(position);
            consumed = consumed.wrapping_add(1);
        }
    }
    word
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub writable_pages: u32,
    pub readonly_pages: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile {
    pub vectors: bool,
    pub window: Window,
    pub value_edges: &'static [u64],
    pub lane_patterns: &'static [u64],
    pub monitor: bool,
}

pub const INTEGER_EDGES: [u64; 11] = [
    0,
    1,
    2,
    0x7f,
    0x80,
    0x7fff_ffff,
    0x8000_0000,
    0xffff_ffff,
    0x7fff_ffff_ffff_ffff,
    0x8000_0000_0000_0000,
    u64::MAX,
];

pub const INTEGER_PROFILE: Profile = Profile {
    vectors: false,
    window: Window { writable_pages: 1, readonly_pages: 1 },
    value_edges: &INTEGER_EDGES,
    lane_patterns: &[],
    monitor: false,
};

#[derive(Clone, Copy, Debug)]
pub struct Family {
    pub name: &'static str,
    pub groups: &'static [Group],
    pub patterns: &'static [Pattern],
    pub profile: Profile,
}

pub const SOURCE_REGISTERS: [u32; 4] = [0, 1, 2, 31];
pub const DESTINATION_REGISTERS: [u32; 4] = [0, 1, 30, 31];
pub const PAIR_SOURCE: [u32; 2] = [1, 31];
pub const PAIR_DESTINATION: [u32; 2] = [0, 31];
pub const IMMEDIATE_12: [u32; 5] = [0, 1, 0xfff, 0x555, 0x800];
pub const IMMEDIATE_16: [u32; 5] = [0, 1, 0xffff, 0x8000, 0x1234];
pub const IMMEDIATE_19: [u32; 5] = [0, 1, 0x7_ffff, 0x4_0000, 0x1_2345];
pub const IMMEDIATE_26: [u32; 5] = [0, 1, 0x3ff_ffff, 0x200_0000, 0x12_3456];
pub const IMMEDIATE_14: [u32; 5] = [0, 1, 0x3fff, 0x2000, 0x1234];
pub const SPARSE_12: [u32; 5] = [0, 1, 0x555, 0xaaa, 0xfff];

#[must_use]
pub const fn register_choice(low: u32, values: &'static [u32]) -> Choice {
    Choice::new(low, REGISTER_WIDTH, values)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::families::ALL;
    use crate::route::route;

    const MAX_STRUCTURE_BITS: u32 = 20;
    const SAMPLE_STRIDE: u64 = 997;

    #[test]
    fn every_pattern_of_every_family_stays_inside_its_group() {
        for family in ALL {
            for pattern in family.patterns {
                assert_eq!(pattern.value & !pattern.mask, 0, "{}", pattern.name);
                assert!(pattern.structure_mask().count_ones() <= MAX_STRUCTURE_BITS, "{}", pattern.name);
                let mut index = 0;
                while index < pattern.word_count() {
                    let word = pattern.word_at(index);
                    assert_eq!(word & pattern.mask, pattern.value, "{} {word:08x}", pattern.name);
                    assert!(family.groups.contains(&route(word)), "{} {word:08x}", pattern.name);
                    index += SAMPLE_STRIDE;
                }
            }
        }
    }

    #[test]
    fn enumerates_every_word_of_a_pattern_once() {
        const CHOICES: [Choice; 1] = [Choice::new(0, 2, &[0, 3])];
        let pattern = Pattern::new("test", 0xffff_fff0, 0x1230, &CHOICES);
        let free = pattern.structure_mask();
        assert_eq!(free, 0xc);
        assert_eq!(pattern.word_count(), 8);
        let mut words: std::vec::Vec<u32> =
            (0..pattern.word_count()).map(|index| pattern.word_at(index)).collect();
        words.sort_unstable();
        words.dedup();
        assert_eq!(words.len(), 8);
        assert!(
            words
                .iter()
                .all(|word| word & 0xffff_fff0 == 0x1230 && (word.trailing_zeros() >= 2 || word & 3 == 3))
        );
    }
}
