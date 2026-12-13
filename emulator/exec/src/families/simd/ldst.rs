use kwemu_state::Exit;
use kwemu_state::field::{Bit, Field, low_double, rd, rn, rm};

use super::lanes::{
    BITS_BYTE, BITS_DOUBLE, BITS_HALF, BITS_WORD, Quad, SIZE_BYTE, SIZE_DOUBLE, SIZE_HALF, SIZE_WORD, ZERO,
    duplicate, element, get, lane_total, put, read, with_element, write, write_vector,
};
use crate::context::Context;
use crate::error::MemoryFault;
use crate::memory::{Memory, Size};

const POST_INDEX: Bit = Bit::new(23);
const LOAD: Bit = Bit::new(22);
const WIDE: Bit = Bit::new(30);
const SINGLE: Bit = Bit::new(24);
const SELEM_HIGH: Bit = Bit::new(21);
const SELECT: Bit = Bit::new(12);
const MULTIPLE_RESERVED: Field = Field::new(21, 16);
const SINGLE_RESERVED: Field = Field::new(20, 16);
const MULTIPLE_OPCODE: Field = Field::new(15, 12);
const SINGLE_OPCODE: Field = Field::new(15, 13);
const SIZE: Field = Field::new(11, 10);
const NO_REGISTER_OFFSET: u32 = 31;
const REGISTER_MASK: u32 = 31;
const BUFFER_WORDS: usize = 8;
const WORD_BYTES: u64 = 8;
const MAX_REGISTERS: u32 = 4;
const MAX_ELEMENTS: usize = 4;
const THREE: u32 = 3;
const TWO: u32 = 2;
const OPCODE_FOUR_STRUCTURES: u32 = 0b0000;
const OPCODE_FOUR_REGISTERS: u32 = 0b0010;
const OPCODE_THREE_STRUCTURES: u32 = 0b0100;
const OPCODE_THREE_REGISTERS: u32 = 0b0110;
const OPCODE_ONE_REGISTER: u32 = 0b0111;
const OPCODE_TWO_STRUCTURES: u32 = 0b1000;
const OPCODE_TWO_REGISTERS: u32 = 0b1010;
const GROUP_BYTE: u32 = 0;
const GROUP_HALF: u32 = 1;
const GROUP_WORD: u32 = 2;
const GROUP_REPLICATE: u32 = 3;
const SELEM_HIGH_SHIFT: u32 = 1;
const INDEX_BYTE_WIDE_SHIFT: u32 = 3;
const INDEX_BYTE_SELECT_SHIFT: u32 = 2;
const INDEX_HALF_WIDE_SHIFT: u32 = 2;
const INDEX_HALF_SELECT_SHIFT: u32 = 1;
const INDEX_WORD_WIDE_SHIFT: u32 = 1;
const OPCODE_GROUP_SHIFT: u32 = 1;
const WORD_SIZE_CODE: u32 = 0;
const DOUBLE_SIZE_CODE: u32 = 1;

type Buffer = [u64; BUFFER_WORDS];

#[derive(Clone, Copy)]
struct Layout {
    repeat: u32,
    structure: u32,
}

#[derive(Clone, Copy)]
struct Access {
    scale: u32,
    index: u32,
    replicate: bool,
}

#[derive(Clone, Copy)]
struct Transfer {
    wide: bool,
    first: u32,
    base: u64,
    post_index: bool,
    base_register: u32,
}

#[expect(clippy::inline_always)]
#[inline(always)]
pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Result<Exit, MemoryFault> {
    if SINGLE.is_set(word) { single(cx, word) } else { multiple(cx, word) }
}

fn layout_of(opcode: u32) -> Option<Layout> {
    let (repeat, structure) = match opcode {
        OPCODE_FOUR_STRUCTURES => (1, MAX_REGISTERS),
        OPCODE_FOUR_REGISTERS => (MAX_REGISTERS, 1),
        OPCODE_THREE_STRUCTURES => (1, THREE),
        OPCODE_THREE_REGISTERS => (THREE, 1),
        OPCODE_ONE_REGISTER => (1, 1),
        OPCODE_TWO_STRUCTURES => (1, TWO),
        OPCODE_TWO_REGISTERS => (TWO, 1),
        _ => return None,
    };
    Some(Layout { repeat, structure })
}

fn post_base<M: Memory>(cx: &Context<'_, M>, word: u32, base: u64, immediate: u64) -> u64 {
    let register = rm(word);
    base.wrapping_add(if register == NO_REGISTER_OFFSET { immediate } else { cx.regs.xr(register) })
}

fn used_lanes<const BITS: u32>(wide: bool) -> u32 {
    let total = lane_total::<BITS>();
    if wide { total } else { total.wrapping_shr(1) }
}

fn gather<const BITS: u32>(wide: bool, structure: u32, buffer: &Buffer, register: u32) -> Quad {
    let mut result = ZERO;
    let mut lane = 0;
    while lane < used_lanes::<BITS>(wide) {
        let source = lane.wrapping_mul(structure).wrapping_add(register);
        put::<BITS>(&mut result, lane, get::<BITS>(buffer, source));
        lane = lane.wrapping_add(1);
    }
    result
}

fn scatter<const BITS: u32>(wide: bool, structure: u32, buffer: &mut Buffer, target: (u32, &Quad)) {
    let (register, value) = target;
    let mut lane = 0;
    while lane < used_lanes::<BITS>(wide) {
        let place = lane.wrapping_mul(structure).wrapping_add(register);
        put::<BITS>(buffer, place, get::<BITS>(value, lane));
        lane = lane.wrapping_add(1);
    }
}

fn from_structures(size: u32, wide: bool, structure: u32, buffer: &Buffer, register: u32) -> Quad {
    match size {
        SIZE_BYTE => gather::<BITS_BYTE>(wide, structure, buffer, register),
        SIZE_HALF => gather::<BITS_HALF>(wide, structure, buffer, register),
        SIZE_WORD => gather::<BITS_WORD>(wide, structure, buffer, register),
        _ => gather::<BITS_DOUBLE>(wide, structure, buffer, register),
    }
}

fn to_structures(size: u32, wide: bool, structure: u32, buffer: &mut Buffer, target: (u32, &Quad)) {
    match size {
        SIZE_BYTE => scatter::<BITS_BYTE>(wide, structure, buffer, target),
        SIZE_HALF => scatter::<BITS_HALF>(wide, structure, buffer, target),
        SIZE_WORD => scatter::<BITS_WORD>(wide, structure, buffer, target),
        _ => scatter::<BITS_DOUBLE>(wide, structure, buffer, target),
    }
}

fn word_address(base: u64, index: u32) -> u64 {
    base.wrapping_add(u64::from(index).wrapping_mul(WORD_BYTES))
}

fn load_words<M: Memory>(cx: &mut Context<'_, M>, base: u64, words: u32) -> Result<Buffer, MemoryFault> {
    let mut buffer = [0; BUFFER_WORDS];
    let mut index = 0;
    while index < words {
        buffer[index as usize] = low_double(cx.load(word_address(base, index), Size::Double)?);
        index = index.wrapping_add(1);
    }
    Ok(buffer)
}

fn store_words<M: Memory>(
    cx: &mut Context<'_, M>,
    base: u64,
    buffer: &Buffer,
    words: u32,
) -> Result<(), MemoryFault> {
    cx.probe_write(base, u64::from(words).wrapping_mul(WORD_BYTES))?;
    let mut index = 0;
    while index < words {
        cx.store(word_address(base, index), Size::Double, u128::from(buffer[index as usize]))?;
        index = index.wrapping_add(1);
    }
    Ok(())
}

fn register_after(first: u32, offset: u32) -> u32 {
    first.wrapping_add(offset) & REGISTER_MASK
}

fn unpack_registers<M: Memory>(
    cx: &mut Context<'_, M>,
    transfer: Transfer,
    layout: Layout,
    (size, buffer): (u32, &Buffer),
) {
    let mut index = 0;
    while index < layout.repeat.wrapping_mul(layout.structure) {
        let value = if layout.structure != 1 {
            from_structures(size, transfer.wide, layout.structure, buffer, index)
        } else if transfer.wide {
            let slot = index.wrapping_mul(TWO) as usize;
            [buffer[slot], buffer[slot.wrapping_add(1)]]
        } else {
            [buffer[index as usize], 0]
        };
        write(cx, register_after(transfer.first, index), value);
        index = index.wrapping_add(1);
    }
}

fn pack_registers<M: Memory>(
    cx: &Context<'_, M>,
    transfer: Transfer,
    layout: Layout,
    (size, buffer): (u32, &mut Buffer),
) {
    let per_register = if transfer.wide { TWO } else { 1 };
    let mut index = 0;
    while index < layout.repeat.wrapping_mul(layout.structure) {
        let value = read(cx, register_after(transfer.first, index));
        if layout.structure == 1 {
            buffer[index.wrapping_mul(per_register) as usize] = value[0];
            if transfer.wide {
                buffer[index.wrapping_mul(TWO).wrapping_add(1) as usize] = value[1];
            }
        } else {
            to_structures(size, transfer.wide, layout.structure, buffer, (index, &value));
        }
        index = index.wrapping_add(1);
    }
}

fn multiple<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Result<Exit, MemoryFault> {
    let post_index = POST_INDEX.is_set(word);
    let reserved = if post_index { SELEM_HIGH.is_set(word) } else { MULTIPLE_RESERVED.get(word) != 0 };
    let Some(layout) = layout_of(MULTIPLE_OPCODE.get(word)) else {
        return Ok(cx.illegal(word));
    };
    let wide = WIDE.is_set(word);
    let size = SIZE.get(word);
    if reserved || (size == SIZE_DOUBLE && !wide && layout.structure != 1) {
        return Ok(cx.illegal(word));
    }
    let registers = layout.repeat.wrapping_mul(layout.structure);
    let words = registers.wrapping_mul(if wide { TWO } else { 1 });
    let base_register = rn(word);
    let base = cx.regs.xsp(base_register);
    let transfer = Transfer { wide, first: rd(word), base, post_index, base_register };
    let bytes = u64::from(words).wrapping_mul(WORD_BYTES);
    if LOAD.is_set(word) {
        let buffer = load_words(cx, base, words)?;
        write_back(cx, word, transfer, bytes);
        unpack_registers(cx, transfer, layout, (size, &buffer));
    } else {
        let mut buffer = [0; BUFFER_WORDS];
        pack_registers(cx, transfer, layout, (size, &mut buffer));
        store_words(cx, base, &buffer, words)?;
        write_back(cx, word, transfer, bytes);
    }
    Ok(Exit::Next)
}

fn write_back<M: Memory>(cx: &mut Context<'_, M>, word: u32, transfer: Transfer, bytes: u64) {
    if transfer.post_index {
        let updated = post_base(cx, word, transfer.base, bytes);
        cx.regs.set_xsp(transfer.base_register, updated);
    }
}

fn access_of(word: u32) -> Option<Access> {
    let wide = u32::from(WIDE.is_set(word));
    let select = u32::from(SELECT.is_set(word));
    let size = SIZE.get(word);
    let opcode = SINGLE_OPCODE.get(word);
    let load = LOAD.is_set(word);
    match opcode.wrapping_shr(OPCODE_GROUP_SHIFT) {
        GROUP_BYTE => Some(Access {
            scale: SIZE_BYTE,
            index: wide.wrapping_shl(INDEX_BYTE_WIDE_SHIFT) | select.wrapping_shl(INDEX_BYTE_SELECT_SHIFT) | size,
            replicate: false,
        }),
        GROUP_HALF if size & 1 == 0 => Some(Access {
            scale: SIZE_HALF,
            index: wide.wrapping_shl(INDEX_HALF_WIDE_SHIFT)
                | select.wrapping_shl(INDEX_HALF_SELECT_SHIFT)
                | size.wrapping_shr(1),
            replicate: false,
        }),
        GROUP_WORD if size == WORD_SIZE_CODE => Some(Access {
            scale: SIZE_WORD,
            index: wide.wrapping_shl(INDEX_WORD_WIDE_SHIFT) | select,
            replicate: false,
        }),
        GROUP_WORD if size == DOUBLE_SIZE_CODE && select == 0 => {
            Some(Access { scale: SIZE_DOUBLE, index: wide, replicate: false })
        }
        GROUP_REPLICATE if load && select == 0 => Some(Access { scale: size, index: 0, replicate: true }),
        _ => None,
    }
}

fn load_element<M: Memory>(cx: &mut Context<'_, M>, scale: u32, address: u64) -> Result<u64, MemoryFault> {
    Ok(low_double(cx.load(address, element_size(scale))?))
}

fn element_size(scale: u32) -> Size {
    match scale {
        SIZE_BYTE => Size::Byte,
        SIZE_HALF => Size::Half,
        SIZE_WORD => Size::Word,
        _ => Size::Double,
    }
}

fn store_element<M: Memory>(
    cx: &mut Context<'_, M>,
    scale: u32,
    address: u64,
    value: u64,
) -> Result<(), MemoryFault> {
    cx.store(address, element_size(scale), u128::from(value))
}

fn element_address(base: u64, bytes: u64, index: u32) -> u64 {
    base.wrapping_add(bytes.wrapping_mul(u64::from(index)))
}

fn single<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Result<Exit, MemoryFault> {
    let post_index = POST_INDEX.is_set(word);
    if !post_index && SINGLE_RESERVED.get(word) != 0 {
        return Ok(cx.illegal(word));
    }
    let Some(access) = access_of(word) else {
        return Ok(cx.illegal(word));
    };
    let opcode_low = SINGLE_OPCODE.get(word) & 1;
    let structures = (opcode_low.wrapping_shl(SELEM_HIGH_SHIFT) | u32::from(SELEM_HIGH.is_set(word))).wrapping_add(1);
    let bytes = 1_u64.wrapping_shl(access.scale);
    let base_register = rn(word);
    let base = cx.regs.xsp(base_register);
    let transfer = Transfer { wide: WIDE.is_set(word), first: rd(word), base, post_index, base_register };
    let total = bytes.wrapping_mul(u64::from(structures));
    if LOAD.is_set(word) {
        let mut elements = [0_u64; MAX_ELEMENTS];
        let mut index = 0;
        while index < structures {
            elements[index as usize] = load_element(cx, access.scale, element_address(base, bytes, index))?;
            index = index.wrapping_add(1);
        }
        write_back(cx, word, transfer, total);
        place_elements(cx, transfer, access, (structures, &elements));
    } else {
        let mut elements = [0_u64; MAX_ELEMENTS];
        let mut index = 0;
        while index < structures {
            let source = read(cx, register_after(transfer.first, index));
            elements[index as usize] = element(&source, access.scale, access.index);
            index = index.wrapping_add(1);
        }
        if structures > 1 {
            cx.probe_write(base, total)?;
        }
        index = 0;
        while index < structures {
            store_element(cx, access.scale, element_address(base, bytes, index), elements[index as usize])?;
            index = index.wrapping_add(1);
        }
        write_back(cx, word, transfer, total);
    }
    Ok(Exit::Next)
}

fn place_elements<M: Memory>(
    cx: &mut Context<'_, M>,
    transfer: Transfer,
    access: Access,
    (structures, elements): (u32, &[u64; MAX_ELEMENTS]),
) {
    let mut index = 0;
    while index < structures {
        let register = register_after(transfer.first, index);
        let value = elements[index as usize];
        if access.replicate {
            write_vector(cx, register, transfer.wide, duplicate(access.scale, value));
        } else {
            let merged = with_element(read(cx, register), access.scale, access.index, value);
            write(cx, register, merged);
        }
        index = index.wrapping_add(1);
    }
}
