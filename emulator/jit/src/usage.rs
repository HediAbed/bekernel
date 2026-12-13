use kwemu_decode::Op;
use kwemu_mmu::types::Block;
use kwemu_state::frame::{NZCV_SLOT, TPIDR_SLOT};

use crate::slots::{is_vector_half, vector_register};

const GENERAL_BITS: u8 = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools)]
pub struct Use {
    pub read: u32,
    pub write: u32,
    pub vread: u32,
    pub vwrite: u32,
    pub tpidr_read: bool,
    pub tpidr_write: bool,
    pub flags_read: bool,
    pub flags_write: bool,
}

impl Use {
    pub fn add(&mut self, other: Self) {
        self.read |= other.read;
        self.write |= other.write;
        self.vread |= other.vread;
        self.vwrite |= other.vwrite;
        self.tpidr_read |= other.tpidr_read;
        self.tpidr_write |= other.tpidr_write;
        self.flags_read |= other.flags_read;
        self.flags_write |= other.flags_write;
    }

    #[must_use]
    pub fn with(self, other: Self) -> Self {
        let mut merged = self;
        merged.add(other);
        merged
    }
}

#[derive(Clone, Copy, Debug)]
pub struct At<'a> {
    pub k: usize,
    pub pc: u64,
    pub b: &'a Block,
    pub word: u32,
    pub self_loop: bool,
}

#[must_use]
pub const fn is_set(mask: u32, index: u8) -> bool {
    mask & (1_u32 << index) != 0
}

#[must_use]
pub fn xbit(slot: u8) -> u32 {
    if slot < GENERAL_BITS { 1_u32 << slot } else { 0 }
}

#[must_use]
pub fn vbit(slot: u8) -> u32 {
    if is_vector_half(slot) { 1_u32 << vector_register(slot) } else { 0 }
}

#[must_use]
pub fn rd(slot: u8) -> Use {
    Use {
        read: xbit(slot),
        vread: vbit(slot),
        tpidr_read: slot == TPIDR_SLOT,
        flags_read: slot == NZCV_SLOT,
        ..Use::default()
    }
}

#[must_use]
pub fn wr(slot: u8) -> Use {
    Use {
        write: xbit(slot),
        vwrite: vbit(slot),
        tpidr_write: slot == TPIDR_SLOT,
        flags_write: slot == NZCV_SLOT,
        ..Use::default()
    }
}

#[must_use]
pub fn abc(op: &Op) -> Use {
    rd(op.b).with(rd(op.c)).with(wr(op.a))
}
