use crate::classify::{HANDLERS, Handler, index_of};
use crate::literal;
use crate::op::{Decoded, Kind, Op};
use crate::pair;
use crate::single;
use crate::slots::ZR_SLOT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZeroLoads {
    Reject,
    Allow,
}

fn transfer(handler: Handler, word: u32, pc: u64, zero: ZeroLoads) -> Option<Decoded> {
    match handler {
        Handler::Literal => literal::decode(word, pc, zero),
        Handler::Pair => pair::decode(word, zero),
        Handler::Single => single::decode(word, zero),
        _ => None,
    }
}

pub fn load_into_zero(word: u32, pc: u64) -> Option<Op> {
    let op = transfer(HANDLERS[index_of(word)], word, pc, ZeroLoads::Allow)?.op;
    let is_pair = is_load_pair(op.kind);
    let writes_zero = op.a == ZR_SLOT || (is_pair && op.c == ZR_SLOT);
    ((is_pair || is_single_load(op.kind)) && writes_zero).then_some(op)
}

pub fn decode(handler: Handler, word: u32, pc: u64) -> Decoded {
    transfer(handler, word, pc, ZeroLoads::Reject).unwrap_or_else(|| Decoded::generic(word, pc, false))
}

const fn is_load_pair(kind: Kind) -> bool {
    matches!(kind, Kind::Ldp32 | Kind::Ldp64 | Kind::Ldp32W | Kind::Ldp64W)
}

const fn is_single_load(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Ldr8I
            | Kind::Ldr16I
            | Kind::Ldr32I
            | Kind::Ldr64I
            | Kind::Ldr8W
            | Kind::Ldr16W
            | Kind::Ldr32W
            | Kind::Ldr64W
            | Kind::Ldr8R
            | Kind::Ldr16R
            | Kind::Ldr32R
            | Kind::Ldr64R
    )
}
