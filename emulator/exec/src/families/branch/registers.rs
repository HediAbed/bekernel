use super::system::CRM_SHIFT;
use kwemu_state::{Feature, Isa};

pub const DCZID: u64 = 4;
pub const CTR: u64 = 0x8444_c004;
pub const COUNTER_FREQUENCY: u64 = 1_000_000_000;
pub const MIDR: u64 = 0x000f_0000;
pub const MPIDR: u64 = 0x8000_0000;
const ID_AA64PFR0: u64 = 0x11;
const ID_AA64DFR0: u64 = 0x6;
const ID_AA64MMFR0: u64 = 0x0000_0111_ff00_0000;
const AES_SHIFT: u32 = 4;
const SHA1_SHIFT: u32 = 8;
const SHA2_SHIFT: u32 = 12;
const CRC32_SHIFT: u32 = 16;
const LSE_SHIFT: u32 = 20;
const SHA3_SHIFT: u32 = 32;
const FIELD_ONE: u64 = 1;
const FIELD_TWO: u64 = 2;
const ID_PFR0_SLOT: u32 = 4_u32.wrapping_shl(CRM_SHIFT);
const ID_DFR0_SLOT: u32 = 5_u32.wrapping_shl(CRM_SHIFT);
const ID_ISAR0_SLOT: u32 = 6_u32.wrapping_shl(CRM_SHIFT);
const ID_MMFR0_SLOT: u32 = 7_u32.wrapping_shl(CRM_SHIFT);

const fn level(wide: bool) -> u64 {
    if wide { FIELD_TWO } else { FIELD_ONE }
}

#[must_use]
pub const fn id_aa64isar0(isa: Isa) -> u64 {
    let mut value = 0;
    if isa.has(Feature::Aes) {
        value |= level(isa.has(Feature::Pmull)).wrapping_shl(AES_SHIFT);
    }
    if isa.has(Feature::Sha1) {
        value |= FIELD_ONE.wrapping_shl(SHA1_SHIFT);
    }
    if isa.has(Feature::Sha2) {
        value |= level(isa.has(Feature::Sha512)).wrapping_shl(SHA2_SHIFT);
    }
    if isa.has(Feature::Crc32) {
        value |= FIELD_ONE.wrapping_shl(CRC32_SHIFT);
    }
    if isa.has(Feature::Lse) {
        value |= FIELD_TWO.wrapping_shl(LSE_SHIFT);
    }
    if isa.has(Feature::Sha3) {
        value |= FIELD_ONE.wrapping_shl(SHA3_SHIFT);
    }
    value
}

#[must_use]
pub const fn id_register(isa: Isa, crm: u32, op2: u32) -> u64 {
    match crm.wrapping_shl(CRM_SHIFT) | op2 {
        ID_PFR0_SLOT => ID_AA64PFR0,
        ID_DFR0_SLOT => ID_AA64DFR0,
        ID_ISAR0_SLOT => id_aa64isar0(isa),
        ID_MMFR0_SLOT => ID_AA64MMFR0,
        _ => 0,
    }
}
