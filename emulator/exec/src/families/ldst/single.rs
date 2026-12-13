use kwemu_state::Exit;
use kwemu_state::field::{Bit, EXTEND_OPTION, Field, RM, RN, RT, VECTOR, sign_extend};
use kwemu_state::arith::extend_reg;

use super::access::{
    SCALE_QUAD, load_integer, load_scaled, set_vector, store_integer, store_scaled, vector,
};
use super::atomic;
use crate::context::Context;
use crate::error::MemoryFault;
use crate::memory::Memory;

const ATOMIC_MASK: u32 = 0x0120_0c00;
const ATOMIC_VALUE: u32 = 0x0020_0000;
const UNSIGNED_OFFSET: Bit = Bit::new(24);
const REGISTER_FORM: Bit = Bit::new(21);
const SCALED_INDEX: Bit = Bit::new(12);
const SIMD_RESERVED: Bit = Bit::new(25);
const INDEX_KIND: Field = Field::new(11, 10);
const SIZE: Field = Field::new(31, 30);
const OPC: Field = Field::new(23, 22);
const IMMEDIATE_12: Field = Field::new(21, 10);
const IMMEDIATE_9: Field = Field::new(20, 12);
const KIND_UNSCALED: u32 = 0;
const KIND_POST: u32 = 1;
const KIND_UNPRIVILEGED: u32 = 2;
const KIND_REGISTER: u32 = 2;
const IMMEDIATE_9_BITS: u32 = 9;
const OPC_STORE: u32 = 0;
const OPC_LOAD: u32 = 1;
const OPC_SIGNED_64: u32 = 2;
const OPC_SIGNED_32: u32 = 3;
const FIRST_QUAD_OPC: u32 = 2;
const SIZE_DOUBLE: u32 = 3;
const SIZE_HALF_MAX: u32 = 1;
const OPTION_WIDE_BIT: u32 = 2;
const BYTE_BITS: u32 = 8;
const LOW_WORD_MASK: u64 = 0xffff_ffff;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Unsigned,
    Unscaled,
    Post,
    Unprivileged,
    Pre,
    Register,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Store,
    ZeroExtend,
    SignExtend64,
    SignExtend32,
    Prefetch,
}

#[derive(Clone, Copy)]
struct Access {
    mode: Mode,
    kind: Kind,
    vector: bool,
    scale: u32,
}

fn mode_of(word: u32) -> Option<Mode> {
    if UNSIGNED_OFFSET.is_set(word) {
        return Some(Mode::Unsigned);
    }
    let index = INDEX_KIND.get(word);
    if !REGISTER_FORM.is_set(word) {
        return Some(match index {
            KIND_UNSCALED => Mode::Unscaled,
            KIND_POST => Mode::Post,
            KIND_UNPRIVILEGED => Mode::Unprivileged,
            _ => Mode::Pre,
        });
    }
    if index == KIND_REGISTER { Some(Mode::Register) } else { None }
}

fn vector_access(size: u32, opc: u32, mode: Mode) -> Option<(Kind, u32)> {
    let mut scale = size;
    if opc >= FIRST_QUAD_OPC {
        if size != 0 {
            return None;
        }
        scale = SCALE_QUAD;
    }
    if mode == Mode::Unprivileged {
        return None;
    }
    Some((if opc & OPC_LOAD == OPC_STORE { Kind::Store } else { Kind::ZeroExtend }, scale))
}

fn integer_kind(size: u32, opc: u32, mode: Mode) -> Option<Kind> {
    let kind = match opc {
        OPC_STORE => Kind::Store,
        OPC_LOAD => Kind::ZeroExtend,
        OPC_SIGNED_64 => {
            if size == SIZE_DOUBLE {
                Kind::Prefetch
            } else {
                Kind::SignExtend64
            }
        }
        OPC_SIGNED_32 if size <= SIZE_HALF_MAX => Kind::SignExtend32,
        _ => return None,
    };
    let rejects_prefetch = matches!(mode, Mode::Post | Mode::Pre | Mode::Unprivileged);
    if kind == Kind::Prefetch && rejects_prefetch { None } else { Some(kind) }
}

fn decode(word: u32) -> Option<Access> {
    let mode = mode_of(word)?;
    if SIMD_RESERVED.is_set(word) {
        return None;
    }
    let size = SIZE.get(word);
    let opc = OPC.get(word);
    let vector = VECTOR.is_set(word);
    if vector {
        let (kind, scale) = vector_access(size, opc, mode)?;
        return Some(Access { mode, kind, vector, scale });
    }
    let kind = integer_kind(size, opc, mode)?;
    Some(Access { mode, kind, vector, scale: size })
}

fn offset_of<M: Memory>(cx: &Context<'_, M>, word: u32, access: Access) -> Option<u64> {
    match access.mode {
        Mode::Unsigned => Some(u64::from(IMMEDIATE_12.get(word)).wrapping_shl(access.scale)),
        Mode::Register => {
            let option = EXTEND_OPTION.get(word);
            if option & OPTION_WIDE_BIT == 0 {
                return None;
            }
            let shift = if SCALED_INDEX.is_set(word) { access.scale } else { 0 };
            Some(extend_reg(cx.regs.xr(RM.get(word)), option, shift))
        }
        _ => Some(sign_extend(u64::from(IMMEDIATE_9.get(word)), IMMEDIATE_9_BITS)),
    }
}

#[derive(Clone, Copy)]
struct Location {
    address: u64,
    writeback: Option<u64>,
    base_register: u32,
    transfer: u32,
}

fn locate<M: Memory>(cx: &Context<'_, M>, word: u32, access: Access, offset: u64) -> Location {
    let base_register = RN.get(word);
    let base = cx.regs.xsp(base_register);
    let moved = base.wrapping_add(offset);
    let updates = matches!(access.mode, Mode::Pre | Mode::Post);
    Location {
        address: if access.mode == Mode::Post { base } else { moved },
        writeback: if updates { Some(moved) } else { None },
        base_register,
        transfer: RT.get(word),
    }
}

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Result<Exit, MemoryFault> {
    if word & ATOMIC_MASK == ATOMIC_VALUE {
        return atomic::memory_operation(cx, word);
    }
    let Some(access) = decode(word) else {
        return Ok(cx.illegal(word));
    };
    let Some(offset) = offset_of(cx, word, access) else {
        return Ok(cx.illegal(word));
    };
    let location = locate(cx, word, access, offset);
    match access.kind {
        Kind::Prefetch => {}
        Kind::Store => store(cx, access, location)?,
        _ => load(cx, access, location)?,
    }
    Ok(Exit::Next)
}

fn write_back<M: Memory>(cx: &mut Context<'_, M>, location: Location) {
    if let Some(value) = location.writeback {
        cx.regs.set_xsp(location.base_register, value);
    }
}

fn store<M: Memory>(cx: &mut Context<'_, M>, access: Access, location: Location) -> Result<(), MemoryFault> {
    if access.vector {
        let value = vector(cx.regs, location.transfer);
        store_scaled(cx, access.scale, location.address, value)?;
    } else {
        let value = cx.regs.xr(location.transfer);
        store_integer(cx, access.scale, location.address, value)?;
    }
    write_back(cx, location);
    Ok(())
}

fn extended(raw: u64, access: Access) -> u64 {
    let width = BYTE_BITS.wrapping_shl(access.scale);
    match access.kind {
        Kind::SignExtend64 => sign_extend(raw, width),
        Kind::SignExtend32 => sign_extend(raw, width) & LOW_WORD_MASK,
        _ => raw,
    }
}

fn load<M: Memory>(cx: &mut Context<'_, M>, access: Access, location: Location) -> Result<(), MemoryFault> {
    if access.vector {
        let value = load_scaled(cx, access.scale, location.address)?;
        write_back(cx, location);
        set_vector(cx.regs, location.transfer, value);
        return Ok(());
    }
    let raw = load_integer(cx, access.scale, location.address)?;
    let value = extended(raw, access);
    write_back(cx, location);
    cx.regs.set_x(location.transfer, value);
    Ok(())
}
