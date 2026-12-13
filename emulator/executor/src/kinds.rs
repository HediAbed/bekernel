use std::collections::BTreeSet;

use kwemu_decode::Kind;
use kwemu_jit::dispatch::{Family, GenericClass, family};

pub const KIND_COUNT: usize = 90;

pub const ALL_KINDS: [Kind; KIND_COUNT] = [
    Kind::Nop,
    Kind::Movi,
    Kind::Movk,
    Kind::Mov,
    Kind::AddI,
    Kind::AddsI,
    Kind::LogicI,
    Kind::AndsI,
    Kind::AddsubR,
    Kind::AddsubsR,
    Kind::AddRr,
    Kind::AddsRr,
    Kind::LogicR,
    Kind::AndsR,
    Kind::LogicRor,
    Kind::Ubfm,
    Kind::Sbfm,
    Kind::Bfm,
    Kind::Extr,
    Kind::Lslv,
    Kind::Lsrv,
    Kind::Asrv,
    Kind::Rorv,
    Kind::Csel,
    Kind::Ccmp,
    Kind::Madd,
    Kind::Maddl,
    Kind::Umulh,
    Kind::Smulh,
    Kind::Udiv,
    Kind::Sdiv,
    Kind::Rev1,
    Kind::Adc,
    Kind::Ldr8I,
    Kind::Ldr16I,
    Kind::Ldr32I,
    Kind::Ldr64I,
    Kind::Ldr8W,
    Kind::Ldr16W,
    Kind::Ldr32W,
    Kind::Ldr64W,
    Kind::Ldr8R,
    Kind::Ldr16R,
    Kind::Ldr32R,
    Kind::Ldr64R,
    Kind::Str8I,
    Kind::Str16I,
    Kind::Str32I,
    Kind::Str64I,
    Kind::Str8W,
    Kind::Str16W,
    Kind::Str32W,
    Kind::Str64W,
    Kind::Str8R,
    Kind::Str16R,
    Kind::Str32R,
    Kind::Str64R,
    Kind::Ldp32,
    Kind::Ldp64,
    Kind::Ldp32W,
    Kind::Ldp64W,
    Kind::Stp32,
    Kind::Stp64,
    Kind::Stp32W,
    Kind::Stp64W,
    Kind::LdrV,
    Kind::LdrQI,
    Kind::LdrQW,
    Kind::LdrQR,
    Kind::StrQI,
    Kind::StrQW,
    Kind::StrQR,
    Kind::LdpQ,
    Kind::LdpQW,
    Kind::StpQ,
    Kind::StpQW,
    Kind::BcondX,
    Kind::CbzX,
    Kind::TbzX,
    Kind::BF,
    Kind::BlF,
    Kind::Bcond,
    Kind::Cbz,
    Kind::Tbz,
    Kind::B,
    Kind::Bl,
    Kind::Br,
    Kind::Blr,
    Kind::Goto,
    Kind::Generic,
];

pub const GENERIC_CLASSES: [GenericClass; 5] = [
    GenericClass::Call,
    GenericClass::XzrLoad,
    GenericClass::Fast,
    GenericClass::Atomic,
    GenericClass::Vector,
];

#[must_use]
pub fn required_translations() -> BTreeSet<String> {
    let kinds =
        ALL_KINDS.into_iter().filter(|kind| family(*kind) != Family::Generic).map(|kind| format!("{kind:?}"));
    let classes = GENERIC_CLASSES.into_iter().map(|class| format!("generic {class:?}"));
    kinds.chain(classes).collect()
}

#[must_use]
pub fn missing_translations(seen: &std::collections::BTreeMap<String, u64>) -> Vec<String> {
    required_translations().into_iter().filter(|label| !seen.contains_key(label)).collect()
}
