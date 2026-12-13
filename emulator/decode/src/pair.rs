use crate::ldst::ZeroLoads;
use crate::op::{Decoded, Kind, Op};
use crate::slots::{is_stack_or_zero, stack_form, vector_slot, zero_form};
use kwemu_state::field::{Bit, Field, RN, RT, RT2, VECTOR, sign_extend};

const INDEX: Field = Field::new(25, 23);
const OPC: Field = Field::new(31, 30);
const LOAD: Bit = Bit::new(22);
const OFFSET: Field = Field::new(21, 15);
const OFFSET_BITS: u32 = 7;
const NO_ALLOCATE: u32 = 0;
const POST_INDEX: u32 = 1;
const PRE_INDEX: u32 = 3;
const OPC_RESERVED: u32 = 3;
const OPC_SIGNED_WORD: u32 = 1;
const OPC_X: u32 = 2;
const VECTOR_BASE_SCALE: u32 = 2;
const X_SCALE: u32 = 3;
const W_SCALE: u32 = 2;
const QUAD_SCALE: u32 = 4;
const SIGNED_WORD: u8 = 32;

const fn writes_back(index: u32) -> bool {
    index == POST_INDEX || index == PRE_INDEX
}

const fn pair_kind(load: bool, wide: bool, writeback: bool) -> Kind {
    match (load, wide, writeback) {
        (true, true, true) => Kind::Ldp64W,
        (true, true, false) => Kind::Ldp64,
        (true, false, true) => Kind::Ldp32W,
        (true, false, false) => Kind::Ldp32,
        (false, true, true) => Kind::Stp64W,
        (false, true, false) => Kind::Stp64,
        (false, false, true) => Kind::Stp32W,
        (false, false, false) => Kind::Stp32,
    }
}

const fn quad_kind(load: bool, writeback: bool) -> Kind {
    match (load, writeback) {
        (true, true) => Kind::LdpQW,
        (true, false) => Kind::LdpQ,
        (false, true) => Kind::StpQW,
        (false, false) => Kind::StpQ,
    }
}

pub fn decode(word: u32, zero: ZeroLoads) -> Option<Decoded> {
    let index = INDEX.get(word);
    let opc = OPC.get(word);
    if index > PRE_INDEX || opc == OPC_RESERVED {
        return None;
    }
    let vector = VECTOR.is_set(word);
    let load = LOAD.is_set(word);
    let signed = !vector && opc == OPC_SIGNED_WORD;
    if signed && (!load || index == NO_ALLOCATE) {
        return None;
    }
    let scale = match (vector, opc) {
        (true, _) => VECTOR_BASE_SCALE + opc,
        (false, OPC_X) => X_SCALE,
        (false, _) => W_SCALE,
    };
    let (first, second) = (RT.get(word), RT2.get(word));
    let writeback = writes_back(index);
    let transfer = Op {
        b: stack_form(RN.get(word)),
        e: u8::from(index != POST_INDEX),
        imm: sign_extend(u64::from(OFFSET.get(word)), OFFSET_BITS) << scale,
        ..Op::of(Kind::Ldp32)
    };
    if !vector {
        let writes_zero = is_stack_or_zero(first) || is_stack_or_zero(second);
        if load && writes_zero && zero == ZeroLoads::Reject {
            return None;
        }
        return Some(Decoded::new(Op {
            kind: pair_kind(load, scale == X_SCALE, writeback),
            a: zero_form(first),
            c: zero_form(second),
            d: if signed { SIGNED_WORD } else { 0 },
            ..transfer
        }));
    }
    let (a, c) = (vector_slot(first), vector_slot(second));
    if scale == QUAD_SCALE {
        return Some(Decoded::new(Op { kind: quad_kind(load, writeback), a, c, ..transfer }));
    }
    if load {
        return None;
    }
    Some(Decoded::new(Op { kind: pair_kind(false, scale == X_SCALE, writeback), a, c, ..transfer }))
}
