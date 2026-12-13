use kwemu_decode::{Kind, Op};

pub const BYTE: u64 = 1;
pub const HALF: u64 = 2;
pub const WORD: u64 = 4;
pub const DOUBLE: u64 = 8;
pub const QUAD: u64 = 16;
pub const PAIR_ELEMENTS: u64 = 2;
pub const MAX_ADDRESSING_MODE: u8 = 2;
pub const MODE_OFFSET: u8 = 0;
pub const MODE_WRITEBACK: u8 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Addressing {
    Offset(u64),
    Register { index: u8, left: u8, right: u8, mask: u64 },
}

#[must_use]
pub const fn width(kind: Kind) -> u64 {
    match kind {
        Kind::Ldr8I | Kind::Ldr8W | Kind::Ldr8R | Kind::Str8I | Kind::Str8W | Kind::Str8R => BYTE,
        Kind::Ldr16I | Kind::Ldr16W | Kind::Ldr16R | Kind::Str16I | Kind::Str16W | Kind::Str16R => HALF,
        Kind::Ldr32I
        | Kind::Ldr32W
        | Kind::Ldr32R
        | Kind::Str32I
        | Kind::Str32W
        | Kind::Str32R
        | Kind::Ldp32
        | Kind::Ldp32W
        | Kind::Stp32
        | Kind::Stp32W => WORD,
        _ => DOUBLE,
    }
}

#[must_use]
pub const fn is_store(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Str8I
            | Kind::Str16I
            | Kind::Str32I
            | Kind::Str64I
            | Kind::Str8W
            | Kind::Str16W
            | Kind::Str32W
            | Kind::Str64W
            | Kind::Str8R
            | Kind::Str16R
            | Kind::Str32R
            | Kind::Str64R
            | Kind::Stp32
            | Kind::Stp64
            | Kind::Stp32W
            | Kind::Stp64W
            | Kind::StrQI
            | Kind::StrQW
            | Kind::StrQR
            | Kind::StpQ
            | Kind::StpQW
    )
}

#[must_use]
pub fn bytes(op: &Op) -> u64 {
    match op.kind {
        Kind::Ldp32
        | Kind::Ldp32W
        | Kind::Ldp64
        | Kind::Ldp64W
        | Kind::Stp32
        | Kind::Stp32W
        | Kind::Stp64
        | Kind::Stp64W => width(op.kind) * PAIR_ELEMENTS,
        Kind::LdrV => 1_u64.wrapping_shl(u32::from(op.d)),
        Kind::LdrQI | Kind::LdrQW | Kind::LdrQR | Kind::StrQI | Kind::StrQW | Kind::StrQR => QUAD,
        Kind::LdpQ | Kind::LdpQW | Kind::StpQ | Kind::StpQW => QUAD * PAIR_ELEMENTS,
        _ => width(op.kind),
    }
}

#[must_use]
pub fn addressing(op: &Op) -> Addressing {
    let before = |pre: u8| Addressing::Offset(if pre != 0 { op.imm } else { 0 });
    match op.kind {
        Kind::Ldr8R
        | Kind::Ldr16R
        | Kind::Ldr32R
        | Kind::Ldr64R
        | Kind::Str8R
        | Kind::Str16R
        | Kind::Str32R
        | Kind::Str64R
        | Kind::LdrQR
        | Kind::StrQR => Addressing::Register { index: op.c, left: op.e, right: op.f, mask: op.imm },
        Kind::Ldr8W
        | Kind::Ldr16W
        | Kind::Ldr32W
        | Kind::Ldr64W
        | Kind::Str8W
        | Kind::Str16W
        | Kind::Str32W
        | Kind::Str64W
        | Kind::LdrQW
        | Kind::StrQW => before(op.f),
        Kind::Ldp32W | Kind::Ldp64W | Kind::Stp32W | Kind::Stp64W | Kind::LdpQW | Kind::StpQW => before(op.e),
        Kind::LdrV => match op.e {
            MODE_OFFSET => Addressing::Offset(op.imm),
            MODE_WRITEBACK => before(op.f),
            _ => Addressing::Register { index: op.c, left: op.f, right: op.g, mask: op.imm },
        },
        _ => Addressing::Offset(op.imm),
    }
}

#[must_use]
pub fn written_back(op: &Op) -> Option<i64> {
    let performed = match op.kind {
        Kind::Ldr8W | Kind::Ldr16W | Kind::Ldr32W | Kind::Ldr64W => op.a != op.b,
        Kind::Ldp32W | Kind::Ldp64W => op.b != op.a && op.b != op.c,
        Kind::Str8W
        | Kind::Str16W
        | Kind::Str32W
        | Kind::Str64W
        | Kind::Stp32W
        | Kind::Stp64W
        | Kind::LdrQW
        | Kind::StrQW
        | Kind::LdpQW
        | Kind::StpQW => true,
        Kind::LdrV => op.e == MODE_WRITEBACK,
        _ => false,
    };
    performed.then_some(op.imm.cast_signed())
}
