#![expect(clippy::inline_always)]

use kwemu_state::layout::values;

use crate::types::{BLOCK_WAYS, Block, Cpu};

pub const NEVER: u32 = word_of(values::NEVER);
pub const COMPILED: u32 = word_of(values::COMPILED);
pub const REF_BIT: u32 = word_of(values::REF_BIT);
pub const ENTERED_BIT: u32 = word_of(values::ENTERED_BIT);
pub const SLOT_MASK: u32 = word_of(values::SLOT_MASK);
pub const EMPTY_PC: u64 = u64::MAX;
pub const RESULT_LEFT_SHIFT: u32 = u8::BITS;
const NO_HEAT: u32 = 0;
const MAX_HEAT: u32 = u32::MAX;
#[expect(clippy::cast_possible_truncation, reason = "the assertion below proves the value fits")]
const WAY_MASK: u8 = (BLOCK_WAYS - 1) as u8;
const HALF: u32 = 2;

const _: () = assert!(BLOCK_WAYS.is_power_of_two() && BLOCK_WAYS <= u8::MAX as usize);
const _: () = assert!(ENTERED_BIT & (REF_BIT | COMPILED | SLOT_MASK) == 0);
const _: () = assert!((values::MAX_MEMBERS << values::MEMBER_SHIFT) <= values::ENTERED_BIT);

#[expect(clippy::cast_possible_truncation, reason = "the assertion proves the value fits")]
#[must_use]
pub const fn word_of(value: usize) -> u32 {
    assert!(value <= u32::MAX as usize);
    value as u32
}

impl Block {
    #[inline(always)]
    #[must_use]
    pub const fn state(&self) -> u32 {
        self.jx.st
    }

    #[inline(always)]
    pub const fn set_state(&mut self, value: u32) {
        self.jx.st = value;
    }

    #[inline(always)]
    const fn start_counting(&mut self, threshold: u32) {
        self.jx = crate::types::BlockState { st: threshold, hits: 0 };
    }
}

impl Cpu {
    #[inline(always)]
    #[must_use]
    pub const fn threshold(&self) -> u32 {
        self.tail.jit.threshold
    }

    #[must_use]
    pub fn heat_of(&self, index: usize) -> u32 {
        let block = self.block(index);
        if block.pc == EMPTY_PC {
            return NO_HEAT;
        }
        let state = block.state();
        if state >= COMPILED {
            MAX_HEAT
        } else if state == NEVER {
            NO_HEAT
        } else {
            self.threshold().saturating_sub(state)
        }
    }

    fn eviction_cost(&self, index: usize) -> (bool, u32) {
        (self.block(index).pc != EMPTY_PC, self.heat_of(index))
    }

    pub fn victim(&mut self, set: usize) -> usize {
        let start = usize::from(self.table.victim[set / BLOCK_WAYS] & WAY_MASK);
        let mut way = start;
        let mut cost = self.eviction_cost(set + start);
        for step in 1..BLOCK_WAYS {
            let other = (start + step) & usize::from(WAY_MASK);
            let other_cost = self.eviction_cost(set + other);
            if other_cost < cost {
                way = other;
                cost = other_cost;
            }
        }
        let (occupied, _) = cost;
        if occupied {
            self.halve_first_survivor(set, way);
        }
        way
    }

    pub fn rotate_victim(&mut self, set: usize) {
        let next = self.table.victim[set / BLOCK_WAYS].wrapping_add(1) & WAY_MASK;
        self.table.victim[set / BLOCK_WAYS] = next;
    }

    fn halve_first_survivor(&mut self, set: usize, way: usize) {
        for step in 1..BLOCK_WAYS {
            let index = set + ((way + step) & usize::from(WAY_MASK));
            let state = self.block(index).state();
            if state != NEVER && state < COMPILED {
                let remaining = self.threshold().saturating_sub(state);
                self.block_mut(index).set_state(state.wrapping_add(remaining / HALF));
                return;
            }
        }
    }

    pub fn new_block(&self, block: &mut Block) {
        block.start_counting(self.threshold());
    }
}
