use core::mem::offset_of;

use crate::abi::{SLOT_BYTES, SLOT_COUNT};
use crate::field::low_byte;
use crate::layout::bytes;
use crate::registers::{Registers, VECTOR_COUNT};

pub const SP_SLOT: u8 = bytes::SLOT_SP;
pub const ZR_SLOT: u8 = bytes::SLOT_ZR;
pub const NZCV_SLOT: u8 = bytes::SLOT_NZCV;
pub const TPIDR_SLOT: u8 = bytes::SLOT_TPIDR;
pub const FIRST_VECTOR_SLOT: u8 = bytes::SLOT_V0;
pub const VECTOR_SLOT_STRIDE: u32 = 2;
pub const GENERAL_SLOT_MASK: usize = 63;
pub const VECTOR_HALF_MASK: usize = VECTOR_COUNT * VECTOR_SLOT_STRIDE as usize - 1;

const _: () = {
    assert!(offset_of!(Registers, sp) == SP_SLOT as usize * SLOT_BYTES);
    assert!(offset_of!(Registers, pc) == ZR_SLOT as usize * SLOT_BYTES);
    assert!(offset_of!(Registers, nzcv) == NZCV_SLOT as usize * SLOT_BYTES);
    assert!(offset_of!(Registers, tpidr_el0) == TPIDR_SLOT as usize * SLOT_BYTES);
    assert!(offset_of!(Registers, v) == FIRST_VECTOR_SLOT as usize * SLOT_BYTES);
    assert!(GENERAL_SLOT_MASK < SLOT_COUNT);
    assert!(FIRST_VECTOR_SLOT as usize + VECTOR_HALF_MASK < SLOT_COUNT);
    assert!(FIRST_VECTOR_SLOT as usize + VECTOR_COUNT * VECTOR_SLOT_STRIDE as usize == SLOT_COUNT);
};

#[must_use]
pub const fn vector_slot(register: u32) -> u8 {
    low_byte(FIRST_VECTOR_SLOT as u32 + VECTOR_SLOT_STRIDE * register)
}

#[inline]
#[must_use]
pub const fn vector_half_index(slot: u8) -> usize {
    FIRST_VECTOR_SLOT as usize + ((slot as usize).wrapping_sub(FIRST_VECTOR_SLOT as usize) & VECTOR_HALF_MASK)
}

#[derive(Debug)]
pub struct Frame<'a> {
    regs: &'a mut Registers,
}

impl<'a> Frame<'a> {
    pub const fn new(regs: &'a mut Registers) -> Self {
        Self { regs }
    }

    #[inline]
    #[must_use]
    pub fn get(&self, slot: u8) -> u64 {
        self.regs.slots_ref().get(usize::from(slot)).copied().unwrap_or(0)
    }

    #[inline]
    pub fn set(&mut self, slot: u8, value: u64) {
        if let Some(cell) = self.regs.slots().get_mut(usize::from(slot)) {
            *cell = value;
        }
    }

    #[inline]
    #[must_use]
    pub fn general(&self, slot: u8) -> u64 {
        self.regs.slots_ref()[usize::from(slot) & GENERAL_SLOT_MASK]
    }

    #[inline]
    pub fn set_general(&mut self, slot: u8, value: u64) {
        self.regs.slots()[usize::from(slot) & GENERAL_SLOT_MASK] = value;
    }

    #[inline]
    #[must_use]
    pub fn vector_half(&self, slot: u8) -> u64 {
        self.regs.slots_ref()[vector_half_index(slot)]
    }

    #[inline]
    pub fn set_vector_half(&mut self, slot: u8, value: u64) {
        self.regs.slots()[vector_half_index(slot)] = value;
    }

    #[inline]
    #[must_use]
    pub fn zero(&self) -> u64 {
        self.regs.pc
    }

    #[inline]
    #[must_use]
    pub const fn nzcv(&self) -> u32 {
        self.regs.nzcv
    }

    #[inline]
    pub const fn set_nzcv(&mut self, flags: u32) {
        self.regs.nzcv = flags;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registers::Vector;

    const MARK: u64 = 0x0123_4567_89ab_cdef;
    const FLAGS: u32 = 0xa000_0000;
    const CONTROL: u32 = 0x0300_0000;
    const FIRST_FREE_SLOT: u8 = 100;
    const LAST_GENERAL: u8 = 30;
    const FOREIGN_ZERO_LANDING: u8 = 64;
    const VECTOR_FIVE: u32 = 5;
    const VECTOR_FIVE_SLOT_OFFSET: u8 = 10;
    const PC_BEFORE_BLOCK: u64 = 0x4000;

    fn registers() -> Registers {
        let mut regs = Registers::ZERO;
        regs.nzcv = FLAGS;
        regs.fpcr = CONTROL;
        regs
    }

    #[test]
    fn the_named_slots_are_the_fields_the_register_file_has_at_those_offsets() {
        let mut regs = registers();
        regs.sp = 1;
        regs.pc = 2;
        regs.tpidr_el0 = 3;
        let frame = Frame::new(&mut regs);
        assert_eq!(frame.get(SP_SLOT), 1);
        assert_eq!(frame.get(ZR_SLOT), 2);
        assert_eq!(frame.get(TPIDR_SLOT), 3);
    }

    #[test]
    fn the_zero_slot_is_the_program_counter_so_a_block_run_sets_it_to_zero_and_a_branch_writes_the_target() {
        let mut regs = registers();
        regs.pc = PC_BEFORE_BLOCK;
        let mut frame = Frame::new(&mut regs);
        frame.set(ZR_SLOT, 0);
        assert_eq!(frame.zero(), 0);
        frame.set(ZR_SLOT, MARK);
        assert_eq!(regs.pc, MARK);
    }

    #[test]
    fn the_flags_slot_holds_nzcv_below_and_fpcr_above_and_the_typed_write_keeps_fpcr() {
        let mut regs = registers();
        let mut frame = Frame::new(&mut regs);
        let slot = frame.get(NZCV_SLOT);
        assert_eq!(slot, u64::from(FLAGS) | (u64::from(CONTROL) << u32::BITS));
        frame.set_nzcv(0);
        assert_eq!(frame.nzcv(), 0);
        assert_eq!(frame.get(NZCV_SLOT), u64::from(CONTROL) << u32::BITS);
        frame.set(NZCV_SLOT, MARK);
        assert_eq!((regs.nzcv, regs.fpcr), (0x89ab_cdef, 0x0123_4567));
    }

    #[test]
    fn every_vector_register_has_a_low_slot_and_the_high_slot_after_it() {
        let mut regs = registers();
        for register in 0..u32::try_from(VECTOR_COUNT).unwrap() {
            let low = vector_slot(register);
            let mut frame = Frame::new(&mut regs);
            frame.set(low, u64::from(register) + 1);
            frame.set(low + 1, u64::from(register) + MARK);
        }
        for (register, vector) in (0_u64..).zip(regs.v.iter()) {
            assert_eq!(*vector, Vector::new(register + 1, register + MARK));
        }
        assert_eq!(vector_slot(VECTOR_FIVE), FIRST_VECTOR_SLOT + VECTOR_FIVE_SLOT_OFFSET);
    }

    #[test]
    fn the_general_registers_are_the_first_slots_and_a_number_past_the_sixty_third_wraps() {
        let mut regs = registers();
        let mut frame = Frame::new(&mut regs);
        frame.set_general(LAST_GENERAL, MARK);
        assert_eq!(frame.general(LAST_GENERAL), MARK);
        assert_eq!(frame.general(LAST_GENERAL + 64), MARK);
        assert_eq!(regs.x[LAST_GENERAL as usize], MARK);
    }

    #[test]
    fn a_vector_half_slot_reaches_the_same_word_as_the_numbered_slot_and_a_foreign_number_lands_inside_the_vectors()
     {
        let mut regs = registers();
        let mut frame = Frame::new(&mut regs);
        for slot in FIRST_VECTOR_SLOT..FIRST_FREE_SLOT {
            frame.set_vector_half(slot, u64::from(slot) + MARK);
        }
        for slot in FIRST_VECTOR_SLOT..FIRST_FREE_SLOT {
            assert_eq!(frame.get(slot), u64::from(slot) + MARK);
            assert_eq!(frame.vector_half(slot), u64::from(slot) + MARK);
        }
        assert_eq!(frame.vector_half(FIRST_FREE_SLOT), frame.get(FIRST_VECTOR_SLOT));
        assert_eq!(frame.vector_half(0), frame.get(FOREIGN_ZERO_LANDING));
    }

    #[test]
    fn a_slot_past_the_end_reads_zero_and_writes_nothing() {
        let mut regs = registers();
        let before = regs;
        let mut frame = Frame::new(&mut regs);
        for slot in FIRST_FREE_SLOT..=u8::MAX {
            assert_eq!(frame.get(slot), 0);
            frame.set(slot, MARK);
        }
        assert_eq!(regs, before);
    }

    #[test]
    fn the_hundred_slots_are_the_hundred_distinct_words_of_the_register_file() {
        let mut regs = Registers::ZERO;
        for slot in 0..FIRST_FREE_SLOT {
            Frame::new(&mut regs).set(slot, u64::from(slot) + MARK);
        }
        let words = regs.slots_ref();
        for slot in 0..FIRST_FREE_SLOT {
            assert_eq!(words[usize::from(slot)], u64::from(slot) + MARK);
        }
        assert_eq!(regs.x[0], MARK);
        assert_eq!(regs.sp, u64::from(SP_SLOT) + MARK);
        assert_eq!(regs.v[VECTOR_COUNT - 1].high, u64::from(FIRST_FREE_SLOT - 1) + MARK);
    }
}
