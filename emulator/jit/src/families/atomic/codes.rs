use kwemu_state::field::BYTE_BITS;

use super::Width;
use crate::wasm::{
    I64_LOAD, I64_LOAD8_U, I64_LOAD16_U, I64_LOAD32_U, I64_STORE, I64_STORE8, I64_STORE16, I64_STORE32,
};

const BYTE_LOG2: u8 = 0;
const HALF_LOG2: u8 = 1;
const WORD_LOG2: u8 = 2;
const DOUBLE_LOG2: u8 = 3;

#[derive(Clone, Copy, Debug)]
pub(super) struct Codes {
    pub plain_load: u8,
    pub plain_store: u8,
    pub load: u8,
    pub store: u8,
    pub add: u8,
    pub and: u8,
    pub or: u8,
    pub xor: u8,
    pub exchange: u8,
    pub compare_exchange: u8,
}

const BYTE_CODES: Codes = Codes {
    plain_load: I64_LOAD8_U,
    plain_store: I64_STORE8,
    load: 0x14,
    store: 0x1b,
    add: 0x22,
    and: 0x30,
    or: 0x37,
    xor: 0x3e,
    exchange: 0x45,
    compare_exchange: 0x4c,
};

const HALF_CODES: Codes = Codes {
    plain_load: I64_LOAD16_U,
    plain_store: I64_STORE16,
    load: 0x15,
    store: 0x1c,
    add: 0x23,
    and: 0x31,
    or: 0x38,
    xor: 0x3f,
    exchange: 0x46,
    compare_exchange: 0x4d,
};

const WORD_CODES: Codes = Codes {
    plain_load: I64_LOAD32_U,
    plain_store: I64_STORE32,
    load: 0x16,
    store: 0x1d,
    add: 0x24,
    and: 0x32,
    or: 0x39,
    xor: 0x40,
    exchange: 0x47,
    compare_exchange: 0x4e,
};

const DOUBLE_CODES: Codes = Codes {
    plain_load: I64_LOAD,
    plain_store: I64_STORE,
    load: 0x11,
    store: 0x18,
    add: 0x1f,
    and: 0x2d,
    or: 0x34,
    xor: 0x3b,
    exchange: 0x42,
    compare_exchange: 0x49,
};

impl Width {
    pub(super) const fn log2(self) -> u8 {
        match self {
            Self::Byte => BYTE_LOG2,
            Self::Half => HALF_LOG2,
            Self::Word => WORD_LOG2,
            Self::Double => DOUBLE_LOG2,
        }
    }

    pub(super) const fn bytes(self) -> u64 {
        1 << self.log2()
    }

    pub(super) const fn bytes32(self) -> i32 {
        1 << self.log2()
    }

    pub(super) const fn bits(self) -> u64 {
        BYTE_BITS as u64 * self.bytes()
    }

    pub(super) const fn mask(self) -> u64 {
        match self {
            Self::Double => u64::MAX,
            _ => (1 << self.bits()) - 1,
        }
    }

    pub(super) const fn codes(self) -> &'static Codes {
        match self {
            Self::Byte => &BYTE_CODES,
            Self::Half => &HALF_CODES,
            Self::Word => &WORD_CODES,
            Self::Double => &DOUBLE_CODES,
        }
    }

    #[must_use]
    pub const fn from_field(field: u8) -> Self {
        match field {
            BYTE_LOG2 => Self::Byte,
            HALF_LOG2 => Self::Half,
            WORD_LOG2 => Self::Word,
            _ => Self::Double,
        }
    }
}
