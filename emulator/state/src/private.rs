use core::mem::{align_of, offset_of, size_of};

use crate::isa::Isa;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct A64Private {
    pub isa: u64,
    pub exclusive_size: u32,
    pub fault: u32,
    pub exclusive_second: u64,
    pub seen_epoch: u64,
    pub epoch_pointer: u64,
    pub stop_tier: u32,
    pub stop_padding: u32,
    pub stop_block: u64,
}

const _: () = {
    use crate::layout::production::a64_private as spec;

    assert!(size_of::<A64Private>() == spec::SIZE);
    assert!(align_of::<A64Private>() == spec::ALIGN);
    assert!(offset_of!(A64Private, isa) == spec::offset::ISA);
    assert!(offset_of!(A64Private, exclusive_size) == spec::offset::EXCL_SIZE);
    assert!(offset_of!(A64Private, fault) == spec::offset::FAULT);
    assert!(offset_of!(A64Private, exclusive_second) == spec::offset::EXCL_VAL2);
    assert!(offset_of!(A64Private, seen_epoch) == spec::offset::SEEN_EPOCH);
    assert!(offset_of!(A64Private, epoch_pointer) == spec::offset::EPOCH_PTR);
    assert!(offset_of!(A64Private, stop_tier) == spec::offset::STOP_TIER);
    assert!(offset_of!(A64Private, stop_padding) == spec::offset::STOP_PAD);
    assert!(offset_of!(A64Private, stop_block) == spec::offset::STOP_BLOCK);
};

impl A64Private {
    pub const ZERO: Self = Self {
        isa: 0,
        exclusive_size: 0,
        fault: 0,
        exclusive_second: 0,
        seen_epoch: 0,
        epoch_pointer: 0,
        stop_tier: 0,
        stop_padding: 0,
        stop_block: 0,
    };

    #[must_use]
    pub const fn isa(&self) -> Isa {
        Isa(self.isa)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_isa_view_reads_the_enabled_features() {
        let mut private = A64Private::ZERO;
        private.isa = crate::isa::Feature::Crc32.bit();
        assert!(private.isa().has(crate::isa::Feature::Crc32));
        assert!(!private.isa().has(crate::isa::Feature::Lse));
    }
}
