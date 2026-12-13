use crate::ldst::ZeroLoads;
use crate::op::{Decoded, Kind, Op};
use crate::slots::{WORD_SIZE, is_stack_or_zero, stack_form, vector_slot, zero_form};
use kwemu_state::field::{
    Bit, EXTEND_OPTION, Field, LOW_WORD_MASK, RM, RN, RT, VECTOR, low_byte, sign_extend,
};

const SIZE: Field = Field::new(31, 30);
const OPC: Field = Field::new(23, 22);
const UNSIGNED_OFFSET: Bit = Bit::new(24);
const REGISTER_MARK: Bit = Bit::new(21);
const INDEX_MODE: Field = Field::new(11, 10);
const UNSCALED_OFFSET: Field = Field::new(20, 12);
const UNSCALED_OFFSET_BITS: u32 = 9;
const SCALED_OFFSET: Field = Field::new(21, 10);
const SCALE_OFFSET: Bit = Bit::new(12);
const INDEX_POST: u32 = 1;
const INDEX_PRE: u32 = 3;
const INDEX_REGISTER: u32 = 2;
const SIZE_DOUBLE: u32 = 3;
const SIZE_LAST_SUBWORD: u32 = 1;
const OPC_STORE: u32 = 0;
const OPC_LOAD: u32 = 1;
const OPC_LOAD_SIGNED_64: u32 = 2;
const OPC_QUAD_MIN: u32 = 2;
const OPC_LOAD_BIT: u32 = 1;
const QUAD_SCALE: u32 = 4;
const SCALE_INDEX_MASK: u32 = 3;
const OPTION_LSL_OR_SXTX_BIT: u32 = 1;
const OPTION_WORD_ONLY_BIT: u32 = 2;
const OPTION_SIGNED_BIT: u32 = 4;
const BYTE_WIDTH: u8 = 8;
const REGISTER_BITS: u8 = 64;
const VECTOR_LOAD_IMMEDIATE: u8 = 0;
const VECTOR_LOAD_WRITEBACK: u8 = 1;
const VECTOR_LOAD_REGISTER: u8 = 2;

const LOAD_IMMEDIATE: [Kind; 4] = [Kind::Ldr8I, Kind::Ldr16I, Kind::Ldr32I, Kind::Ldr64I];
const LOAD_WRITEBACK: [Kind; 4] = [Kind::Ldr8W, Kind::Ldr16W, Kind::Ldr32W, Kind::Ldr64W];
const LOAD_REGISTER: [Kind; 4] = [Kind::Ldr8R, Kind::Ldr16R, Kind::Ldr32R, Kind::Ldr64R];
const STORE_IMMEDIATE: [Kind; 4] = [Kind::Str8I, Kind::Str16I, Kind::Str32I, Kind::Str64I];
const STORE_WRITEBACK: [Kind; 4] = [Kind::Str8W, Kind::Str16W, Kind::Str32W, Kind::Str64W];
const STORE_REGISTER: [Kind; 4] = [Kind::Str8R, Kind::Str16R, Kind::Str32R, Kind::Str64R];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Immediate,
    Post,
    Pre,
    Register,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Access {
    Store,
    ZeroExtend,
    SignExtend64,
    SignExtend32,
    Prefetch,
}

#[derive(Clone, Copy, Debug)]
struct Address {
    mode: Mode,
    offset: u64,
    left: u8,
    right: u8,
    mask: u64,
}

fn mode_of(word: u32) -> Option<Mode> {
    if UNSIGNED_OFFSET.is_set(word) {
        return Some(Mode::Immediate);
    }
    let index = INDEX_MODE.get(word);
    if !REGISTER_MARK.is_set(word) {
        return Some(match index {
            INDEX_POST => Mode::Post,
            INDEX_PRE => Mode::Pre,
            _ => Mode::Immediate,
        });
    }
    (index == INDEX_REGISTER).then_some(Mode::Register)
}

fn access_of(word: u32, unprivileged: bool) -> Option<(Access, u32)> {
    let size = SIZE.get(word);
    let opc = OPC.get(word);
    if !VECTOR.is_set(word) {
        let access = match opc {
            OPC_STORE => Access::Store,
            OPC_LOAD => Access::ZeroExtend,
            OPC_LOAD_SIGNED_64 if size == SIZE_DOUBLE => Access::Prefetch,
            OPC_LOAD_SIGNED_64 => Access::SignExtend64,
            _ if size <= SIZE_LAST_SUBWORD => Access::SignExtend32,
            _ => return None,
        };
        return Some((access, size));
    }
    let quad = opc >= OPC_QUAD_MIN;
    if (quad && size != 0) || unprivileged {
        return None;
    }
    let access = if opc & OPC_LOAD_BIT == 0 { Access::Store } else { Access::ZeroExtend };
    Some((access, if quad { QUAD_SCALE } else { size }))
}

fn address_of(word: u32, mode: Mode, scale: u32) -> Option<Address> {
    let unscaled = sign_extend(u64::from(UNSCALED_OFFSET.get(word)), UNSCALED_OFFSET_BITS);
    let immediate = |offset| Some(Address { mode, offset, left: 0, right: 0, mask: 0 });
    match mode {
        Mode::Immediate if UNSIGNED_OFFSET.is_set(word) => {
            immediate(u64::from(SCALED_OFFSET.get(word)) << scale)
        }
        Mode::Register => register_address(word, scale),
        _ => immediate(unscaled),
    }
}

fn register_address(word: u32, scale: u32) -> Option<Address> {
    let option = EXTEND_OPTION.get(word);
    if option & OPTION_WORD_ONLY_BIT == 0 {
        return None;
    }
    let amount = if SCALE_OFFSET.is_set(word) { low_byte(scale) } else { 0 };
    let (left, right, mask) = if option & OPTION_LSL_OR_SXTX_BIT != 0 {
        (amount, 0, u64::MAX)
    } else {
        let mask = if option & OPTION_SIGNED_BIT != 0 { u64::MAX } else { LOW_WORD_MASK << amount };
        (WORD_SIZE, WORD_SIZE - amount, mask)
    };
    Some(Address { mode: Mode::Register, offset: 0, left, right, mask })
}

fn scale_index(scale: u32) -> usize {
    (scale & SCALE_INDEX_MASK) as usize
}

fn kind_for(mode: Mode, immediate: Kind, writeback: Kind, register: Kind) -> Kind {
    match mode {
        Mode::Immediate => immediate,
        Mode::Post | Mode::Pre => writeback,
        Mode::Register => register,
    }
}

fn access_op(word: u32, address: Address, kind: Kind, data: u8) -> Op {
    let base = Op { a: data, b: stack_form(RN.get(word)), ..Op::of(kind) };
    match address.mode {
        Mode::Immediate => Op { imm: address.offset, ..base },
        Mode::Post | Mode::Pre => Op { f: u8::from(address.mode == Mode::Pre), imm: address.offset, ..base },
        Mode::Register => {
            Op { c: zero_form(RM.get(word)), e: address.left, f: address.right, imm: address.mask, ..base }
        }
    }
}

fn store_op(word: u32, address: Address, scale: u32) -> Op {
    let register = RT.get(word);
    let data = if VECTOR.is_set(word) { vector_slot(register) } else { zero_form(register) };
    let kind = if scale == QUAD_SCALE {
        kind_for(address.mode, Kind::StrQI, Kind::StrQW, Kind::StrQR)
    } else {
        let index = scale_index(scale);
        kind_for(address.mode, STORE_IMMEDIATE[index], STORE_WRITEBACK[index], STORE_REGISTER[index])
    };
    access_op(word, address, kind, data)
}

fn vector_load_op(word: u32, address: Address, scale: u32) -> Op {
    let data = vector_slot(RT.get(word));
    if scale == QUAD_SCALE {
        let kind = kind_for(address.mode, Kind::LdrQI, Kind::LdrQW, Kind::LdrQR);
        return access_op(word, address, kind, data);
    }
    let load = access_op(word, address, Kind::LdrV, data);
    let log2_size = low_byte(scale);
    match address.mode {
        Mode::Immediate => Op { d: log2_size, e: VECTOR_LOAD_IMMEDIATE, ..load },
        Mode::Post | Mode::Pre => Op { d: log2_size, e: VECTOR_LOAD_WRITEBACK, ..load },
        Mode::Register => {
            Op { d: log2_size, e: VECTOR_LOAD_REGISTER, g: address.right, f: address.left, ..load }
        }
    }
}

fn integer_load_op(word: u32, address: Address, scale: u32, access: Access) -> Op {
    let width = BYTE_WIDTH << scale;
    let extension = if access == Access::ZeroExtend { 0 } else { REGISTER_BITS - width };
    let index = scale_index(scale);
    let kind = kind_for(address.mode, LOAD_IMMEDIATE[index], LOAD_WRITEBACK[index], LOAD_REGISTER[index]);
    let load = access_op(word, address, kind, zero_form(RT.get(word)));
    Op { d: extension, g: u8::from(access == Access::SignExtend32), ..load }
}

pub fn decode(word: u32, zero: ZeroLoads) -> Option<Decoded> {
    let mode = mode_of(word)?;
    let unprivileged = !UNSIGNED_OFFSET.is_set(word)
        && !REGISTER_MARK.is_set(word)
        && INDEX_MODE.get(word) == INDEX_REGISTER;
    let (access, scale) = access_of(word, unprivileged)?;
    if access == Access::Prefetch && (matches!(mode, Mode::Post | Mode::Pre) || unprivileged) {
        return None;
    }
    let address = address_of(word, mode, scale)?;
    let register = RT.get(word);
    Some(Decoded::new(match access {
        Access::Prefetch => return Some(Decoded::nop()),
        Access::Store => store_op(word, address, scale),
        _ if VECTOR.is_set(word) => vector_load_op(word, address, scale),
        _ if is_stack_or_zero(register) && zero == ZeroLoads::Reject => return None,
        _ => integer_load_op(word, address, scale, access),
    }))
}
