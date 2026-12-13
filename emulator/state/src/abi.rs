#![allow(unsafe_code)]

use core::mem::{align_of, offset_of, size_of};

use crate::registers::{GENERAL_COUNT, Registers, VECTOR_COUNT, Vector};

pub const SLOT_BYTES: usize = size_of::<u64>();
pub const SLOT_COUNT: usize = size_of::<Registers>() / SLOT_BYTES;

const _: () = {
    assert!(size_of::<Registers>() == SLOT_COUNT * SLOT_BYTES);
    assert!(align_of::<Registers>() >= align_of::<u64>());
    assert!(offset_of!(Registers, x) == 0);
    assert!(offset_of!(Registers, sp) == size_of::<[u64; GENERAL_COUNT]>());
    assert!(offset_of!(Registers, pc) == offset_of!(Registers, sp) + size_of::<u64>());
    assert!(offset_of!(Registers, nzcv) == offset_of!(Registers, pc) + size_of::<u64>());
    assert!(offset_of!(Registers, fpcr) == offset_of!(Registers, nzcv) + size_of::<u32>());
    assert!(offset_of!(Registers, fpsr) == offset_of!(Registers, fpcr) + size_of::<u32>());
    assert!(offset_of!(Registers, reserved) == offset_of!(Registers, fpsr) + size_of::<u32>());
    assert!(offset_of!(Registers, tpidr_el0) == offset_of!(Registers, reserved) + size_of::<u32>());
    assert!(offset_of!(Registers, v) == offset_of!(Registers, tpidr_el0) + size_of::<u64>());
    assert!(size_of::<Registers>() == offset_of!(Registers, v) + size_of::<[Vector; VECTOR_COUNT]>());
};

impl Registers {
    #[inline]
    pub fn slots(&mut self) -> &mut [u64; SLOT_COUNT] {
        unsafe { &mut *core::ptr::from_mut(self).cast::<[u64; SLOT_COUNT]>() }
    }

    #[inline]
    #[must_use]
    pub fn slots_ref(&self) -> &[u64; SLOT_COUNT] {
        unsafe { &*core::ptr::from_ref(self).cast::<[u64; SLOT_COUNT]>() }
    }
}
