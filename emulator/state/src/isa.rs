#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Feature {
    Aes = 0,
    Pmull = 1,
    Sha1 = 2,
    Sha2 = 3,
    Crc32 = 4,
    Lse = 5,
    Sha512 = 6,
    Sha3 = 7,
}

impl Feature {
    pub const ALL: [Self; FEATURE_COUNT] =
        [Self::Aes, Self::Pmull, Self::Sha1, Self::Sha2, Self::Crc32, Self::Lse, Self::Sha512, Self::Sha3];

    #[must_use]
    pub const fn bit(self) -> u64 {
        1 << self as u32
    }
}

pub const FEATURE_COUNT: usize = 8;

const _: () = {
    use crate::layout::values;

    assert!(Feature::Aes.bit() == values::ISA_AES as u64);
    assert!(Feature::Pmull.bit() == values::ISA_PMULL as u64);
    assert!(Feature::Sha1.bit() == values::ISA_SHA1 as u64);
    assert!(Feature::Sha2.bit() == values::ISA_SHA2 as u64);
    assert!(Feature::Crc32.bit() == values::ISA_CRC32 as u64);
    assert!(Feature::Lse.bit() == values::ISA_LSE as u64);
    assert!(Feature::Sha512.bit() == values::ISA_SHA512 as u64);
    assert!(Feature::Sha3.bit() == values::ISA_SHA3 as u64);
};

const fn all_features() -> u64 {
    let mut mask = 0;
    let mut index = 0;
    while index < FEATURE_COUNT {
        mask |= Feature::ALL[index].bit();
        index += 1;
    }
    mask
}

pub const IMPLEMENTED: u64 = all_features();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Isa(pub u64);

impl Isa {
    #[must_use]
    pub const fn has(self, feature: Feature) -> bool {
        IMPLEMENTED & feature.bit() != 0 && self.0 & feature.bit() != 0
    }

    #[must_use]
    pub const fn enabled_from(requested: u64) -> u64 {
        let implemented = requested & IMPLEMENTED;
        if implemented & Feature::Sha2.bit() == 0 {
            implemented & !Feature::Sha512.bit()
        } else {
            implemented
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn implements_every_feature_bit_once() {
        assert_eq!(IMPLEMENTED, u64::from(u8::MAX));
        assert_eq!(Feature::Crc32.bit(), 0x10);
    }

    #[test]
    fn requested_features_are_cut_to_the_implemented_ones_and_sha512_needs_sha2() {
        assert_eq!(Isa::enabled_from(u64::MAX), IMPLEMENTED);
        assert_eq!(Isa::enabled_from(Feature::Sha512.bit() | Feature::Aes.bit()), Feature::Aes.bit());
        assert_eq!(
            Isa::enabled_from(Feature::Sha512.bit() | Feature::Sha2.bit()),
            Feature::Sha512.bit() | Feature::Sha2.bit()
        );
        assert_eq!(Isa::enabled_from(1 << (u64::BITS - 1)), 0);
    }

    #[test]
    fn a_feature_is_present_only_when_enabled() {
        let only_sha512 = Isa(Feature::Sha512.bit());
        assert!(only_sha512.has(Feature::Sha512));
        assert!(!only_sha512.has(Feature::Crc32));
    }
}
