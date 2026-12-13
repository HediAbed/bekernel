#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Nop,
    Movi,
    Movk,
    Mov,
    AddI,
    AddsI,
    LogicI,
    AndsI,
    AddsubR,
    AddsubsR,
    AddRr,
    AddsRr,
    LogicR,
    AndsR,
    LogicRor,
    Ubfm,
    Sbfm,
    Bfm,
    Extr,
    Lslv,
    Lsrv,
    Asrv,
    Rorv,
    Csel,
    Ccmp,
    Madd,
    Maddl,
    Umulh,
    Smulh,
    Udiv,
    Sdiv,
    Rev1,
    Adc,
    Ldr8I,
    Ldr16I,
    Ldr32I,
    Ldr64I,
    Ldr8W,
    Ldr16W,
    Ldr32W,
    Ldr64W,
    Ldr8R,
    Ldr16R,
    Ldr32R,
    Ldr64R,
    Str8I,
    Str16I,
    Str32I,
    Str64I,
    Str8W,
    Str16W,
    Str32W,
    Str64W,
    Str8R,
    Str16R,
    Str32R,
    Str64R,
    Ldp32,
    Ldp64,
    Ldp32W,
    Ldp64W,
    Stp32,
    Stp64,
    Stp32W,
    Stp64W,
    LdrV,
    LdrQI,
    LdrQW,
    LdrQR,
    StrQI,
    StrQW,
    StrQR,
    LdpQ,
    LdpQW,
    StpQ,
    StpQW,
    BcondX,
    CbzX,
    TbzX,
    BF,
    BlF,
    Bcond,
    Cbz,
    Tbz,
    B,
    Bl,
    Br,
    Blr,
    Goto,
    Generic,
}

kwemu_state::assert_kind_numbers!(Kind);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Op {
    pub kind: Kind,
    pub a: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub f: u8,
    pub g: u8,
    pub imm: u64,
}

const _: () = {
    use core::mem::{align_of, offset_of, size_of};
    use kwemu_state::layout::production::op as spec;

    assert!(size_of::<Op>() == spec::SIZE);
    assert!(align_of::<Op>() == spec::ALIGN);
    assert!(offset_of!(Op, kind) == spec::offset::H);
    assert!(offset_of!(Op, a) == spec::offset::A);
    assert!(offset_of!(Op, b) == spec::offset::B);
    assert!(offset_of!(Op, c) == spec::offset::C);
    assert!(offset_of!(Op, d) == spec::offset::D);
    assert!(offset_of!(Op, e) == spec::offset::E);
    assert!(offset_of!(Op, f) == spec::offset::F);
    assert!(offset_of!(Op, g) == spec::offset::G);
    assert!(offset_of!(Op, imm) == spec::offset::IMM);
};

pub const RETURN_FORM: u8 = 1;

impl Op {
    #[must_use]
    pub const fn of(kind: Kind) -> Self {
        Self { kind, a: 0, b: 0, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0 }
    }

    #[must_use]
    pub const fn is_return(self) -> bool {
        matches!(self.kind, Kind::Br) && self.d == RETURN_FORM
    }

    #[must_use]
    pub const fn aux(self) -> u32 {
        u32::from_le_bytes([self.d, self.e, self.f, self.g])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decoded {
    pub op: Op,
    pub ends: bool,
}

impl Decoded {
    #[must_use]
    pub const fn new(op: Op) -> Self {
        Self { op, ends: false }
    }

    #[must_use]
    pub const fn terminal(op: Op) -> Self {
        Self { op, ends: true }
    }

    #[must_use]
    pub const fn nop() -> Self {
        Self::new(Op::of(Kind::Nop))
    }

    #[must_use]
    pub const fn mov(destination: u8, source: u8, mask: u64) -> Self {
        Self::new(Op { a: destination, b: source, imm: mask, ..Op::of(Kind::Mov) })
    }

    #[must_use]
    pub const fn movi(destination: u8, value: u64) -> Self {
        Self::new(Op { a: destination, imm: value, ..Op::of(Kind::Movi) })
    }

    #[must_use]
    pub const fn generic(word: u32, pc: u64, ends: bool) -> Self {
        let [d, e, f, g] = word.to_le_bytes();
        Self { op: Op { kind: Kind::Generic, a: 0, b: 0, c: 0, d, e, f, g, imm: pc }, ends }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{align_of, size_of};

    const OP_BYTES: usize = 16;
    const OP_ALIGNMENT: usize = 8;
    const KIND_COUNT: usize = 90;
    const WORD: u32 = 0xdead_beef;
    const PC: u64 = 0x1234_5678_9abc_def0;

    #[test]
    fn keeps_the_sixteen_byte_layout_of_the_op() {
        assert_eq!(size_of::<Op>(), OP_BYTES);
        assert_eq!(align_of::<Op>(), OP_ALIGNMENT);
        assert_eq!(Kind::Generic as usize + 1, KIND_COUNT);
    }

    #[test]
    fn a_generic_op_carries_the_raw_word_and_the_pc() {
        let decoded = Decoded::generic(WORD, PC, true);
        assert_eq!(decoded.op.aux(), WORD);
        assert_eq!(decoded.op.imm, PC);
        assert!(decoded.ends);
    }
}
