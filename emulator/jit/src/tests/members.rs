use kwemu_decode::{Kind, Op};
use kwemu_state::frame::ZR_SLOT;

use crate::dispatch::{Family, Generics, family, supported, usage};
use crate::offsets::{DTLB_MASK, TLB_ADD_OFF, TLB_R_OFF, TLB_W_OFF};
use crate::usage::xbit;

const KIND_COUNTS: [(Family, usize); 5] =
    [(Family::Alu, 18), (Family::Bits, 15), (Family::Mem, 43), (Family::Branch, 13), (Family::Generic, 1)];

#[test]
fn the_tlb_offsets_come_from_the_layout_contract() {
    assert_eq!(TLB_R_OFF, 72 + 1728);
    assert_eq!(TLB_W_OFF, 72 + 18112);
    assert_eq!(TLB_ADD_OFF, 8);
    assert_eq!(DTLB_MASK, 1023 << 4);
}

#[test]
fn every_kind_has_exactly_one_family() {
    let mut counts = [0_usize; KIND_COUNTS.len()];
    for index in 0..=Kind::Generic as u8 {
        let kind = unsafe_kind(index);
        let owner = family(kind);
        let at = KIND_COUNTS.iter().position(|(candidate, _)| *candidate == owner).unwrap();
        counts[at] += 1;
    }
    for (at, (_, expected)) in KIND_COUNTS.iter().enumerate() {
        assert_eq!(counts[at], *expected);
    }
}

fn unsafe_kind(index: u8) -> Kind {
    const ALL: [Kind; 90] = {
        use Kind::*;
        [
            Nop, Movi, Movk, Mov, AddI, AddsI, LogicI, AndsI, AddsubR, AddsubsR, AddRr, AddsRr, LogicR,
            AndsR, LogicRor, Ubfm, Sbfm, Bfm, Extr, Lslv, Lsrv, Asrv, Rorv, Csel, Ccmp, Madd, Maddl, Umulh,
            Smulh, Udiv, Sdiv, Rev1, Adc, Ldr8I, Ldr16I, Ldr32I, Ldr64I, Ldr8W, Ldr16W, Ldr32W, Ldr64W,
            Ldr8R, Ldr16R, Ldr32R, Ldr64R, Str8I, Str16I, Str32I, Str64I, Str8W, Str16W, Str32W, Str64W,
            Str8R, Str16R, Str32R, Str64R, Ldp32, Ldp64, Ldp32W, Ldp64W, Stp32, Stp64, Stp32W, Stp64W, LdrV,
            LdrQI, LdrQW, LdrQR, StrQI, StrQW, StrQR, LdpQ, LdpQW, StpQ, StpQW, BcondX, CbzX, TbzX, BF, BlF,
            Bcond, Cbz, Tbz, B, Bl, Br, Blr, Goto, Generic,
        ]
    };
    ALL[usize::from(index)]
}

#[test]
fn the_mem_family_rejects_what_the_decoder_never_makes() {
    let odd_extension = Op { d: 5, ..Op::of(Kind::Ldr8I) };
    assert!(!supported(&Generics::NONE, &odd_extension));
    let signed_byte = Op { d: 56, ..Op::of(Kind::Ldr8I) };
    assert!(supported(&Generics::NONE, &signed_byte));
    assert!(!supported(&Generics::NONE, &Op { d: 4, ..Op::of(Kind::LdrV) }));
    assert!(!supported(&Generics::NONE, &Op { e: 3, ..Op::of(Kind::LdrV) }));
    assert!(!supported(&Generics::NONE, &Op { d: 1, ..Op::of(Kind::Ldp32) }));
    assert!(supported(&Generics::NONE, &Op { d: 32, ..Op::of(Kind::Ldp32W) }));
    assert!(!supported(&Generics::NONE, &Op { g: 2, ..Op::of(Kind::Ldr32I) }));
    assert!(supported(&Generics::NONE, &Op::of(Kind::B)));
}

#[test]
fn writeback_forms_write_their_base_and_stores_only_read_their_data() {
    let store = Op { a: 1, b: 2, ..Op::of(Kind::Str64W) };
    let used = usage(&Generics::NONE, &store);
    assert_eq!((used.read, used.write), (xbit(1) | xbit(2), xbit(2)));
    let load = Op { a: 1, b: 2, c: 3, ..Op::of(Kind::Ldp64W) };
    let used = usage(&Generics::NONE, &load);
    assert_eq!((used.read, used.write), (xbit(2), xbit(1) | xbit(2) | xbit(3)));
    let into_zero = Op { a: ZR_SLOT, b: 2, ..Op::of(Kind::Ldr64I) };
    assert_eq!(usage(&Generics::NONE, &into_zero).write, 0);
}
