use kwemu_state::Exit;
use kwemu_state::field::{Bit, Field, rd, rm, rn, sign_extend};

use super::swar::{self, Permute};
use super::lanes::{
    BITS_BYTE, BITS_HALF, BITS_WORD, Quad, SIZE_DOUBLE, SIZE_WORD, duplicate, element, element_bits, read, replicate,
    with_element, write,
    write_scalar, write_vector,
};
use crate::context::Context;
use crate::families::fp::arith::expand_immediate;
use crate::memory::Memory;
use crate::shared::fpu::{DOUBLE, SINGLE};
use crate::shared::quad_lanes::{from_bytes, to_bytes};

const SCALAR_COPY_MASK: u32 = 0xdfe0_8400;
const SCALAR_COPY_VALUE: u32 = 0x5e00_0400;
const COPY_MASK: u32 = 0x9fe0_8400;
const COPY_VALUE: u32 = 0x0e00_0400;
const TABLE_MASK: u32 = 0xbf20_8c00;
const TABLE_VALUE: u32 = 0x0e00_0000;
const PERMUTE_VALUE: u32 = 0x0e00_0800;
const EXTRACT_MASK: u32 = 0xbf20_8400;
const EXTRACT_VALUE: u32 = 0x2e00_0000;
const IMMEDIATE_MASK: u32 = 0x9ff8_0400;
const IMMEDIATE_VALUE: u32 = 0x0f00_0400;
const LOGICAL_MASK: u32 = 0x9f20_fc00;
const LOGICAL_VALUE: u32 = 0x0e20_1c00;

const WIDE: Bit = Bit::new(30);
const OP: Bit = Bit::new(29);
const HALF_PRECISION: Bit = Bit::new(11);
const TABLE_EXTENDS: Bit = Bit::new(12);
const SIZE: Field = Field::new(23, 22);
const IMM5: Field = Field::new(20, 16);
const IMM4: Field = Field::new(14, 11);
const SCALAR_RESERVED: Field = Field::new(14, 11);
const CMODE: Field = Field::new(15, 12);
const IMM8_HIGH: Field = Field::new(18, 16);
const IMM8_LOW: Field = Field::new(9, 5);
const TABLE_LENGTH: Field = Field::new(14, 13);
const PERMUTE_OPCODE: Field = Field::new(14, 12);
const LOGICAL_KIND: Field = Field::new(23, 22);
const IMM8_HIGH_SHIFT: u32 = 5;
const LOW_NIBBLE: u32 = 15;
const COPY_DUP_ELEMENT: u32 = 0b0000;
const COPY_DUP_GENERAL: u32 = 0b0001;
const COPY_INS_GENERAL: u32 = 0b0011;
const COPY_SMOV: u32 = 0b0101;
const COPY_UMOV: u32 = 0b0111;
const QUAD_BYTES: usize = 16;
const TABLE_BYTES: usize = 64;
const QUAD_BYTES_PER_REGISTER: u32 = 16;
const REGISTER_MASK: u32 = 31;
const PERMUTE_KIND_MASK: u32 = 3;
const PERMUTE_UNZIP: u32 = 1;
const PERMUTE_TRANSPOSE: u32 = 2;
const PERMUTE_PART_SHIFT: u32 = 2;
const EXTRACT_NARROW_LIMIT: u32 = 8;
const NARROW_BYTES: u32 = 8;
const LOGICAL_AND: u32 = 0;
const LOGICAL_BIC: u32 = 1;
const LOGICAL_ORR: u32 = 2;
const LOGICAL_ORN: u32 = 3;
const LOGICAL_EOR: u32 = 4;
const LOGICAL_BSL: u32 = 5;
const LOGICAL_BIT: u32 = 6;
const LOGICAL_OP_SHIFT: u32 = 2;
const CMODE_GROUP_SHIFT: u32 = 1;
const CMODE_LOW_BIT: u32 = 1;
const CMODE_MSL_FIRST: u32 = 12;
const CMODE_MOVI_64: u32 = 14;
const GROUP_WORD_0: u32 = 0;
const GROUP_WORD_8: u32 = 1;
const GROUP_WORD_16: u32 = 2;
const GROUP_WORD_24: u32 = 3;
const GROUP_HALF_0: u32 = 4;
const GROUP_HALF_8: u32 = 5;
const GROUP_SHIFTING_ONES: u32 = 6;
const SHIFT_8: u32 = 8;
const SHIFT_16: u32 = 16;
const SHIFT_24: u32 = 24;
const ONES_8: u64 = 0xff;
const ONES_16: u64 = 0xffff;
const IMM8_BITS: u32 = 8;

#[expect(clippy::inline_always)]
#[inline(always)]
pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if word & LOGICAL_MASK == LOGICAL_VALUE {
        logical(cx, word)
    } else if word & COPY_MASK == COPY_VALUE {
        copy(cx, word)
    } else if word & IMMEDIATE_MASK == IMMEDIATE_VALUE {
        modified_immediate(cx, word)
    } else if word & TABLE_MASK == PERMUTE_VALUE {
        permute(cx, word)
    } else if word & EXTRACT_MASK == EXTRACT_VALUE {
        extract(cx, word)
    } else if word & SCALAR_COPY_MASK == SCALAR_COPY_VALUE {
        scalar_copy(cx, word)
    } else if word & TABLE_MASK == TABLE_VALUE {
        table_lookup(cx, word)
    } else {
        cx.illegal(word)
    }
}

fn size_and_index(imm5: u32) -> Option<(u32, u32)> {
    if imm5 & LOW_NIBBLE == 0 {
        return None;
    }
    let size = imm5.trailing_zeros();
    Some((size, imm5.wrapping_shr(size.wrapping_add(1))))
}

fn scalar_copy<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if OP.is_set(word) || SCALAR_RESERVED.get(word) != 0 {
        return cx.illegal(word);
    }
    let Some((size, index)) = size_and_index(IMM5.get(word)) else {
        return cx.illegal(word);
    };
    let value = element(&read(cx, rn(word)), size, index);
    write_scalar(cx, rd(word), value);
    Exit::Next
}

fn copy<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let wide = WIDE.is_set(word);
    let Some((size, index)) = size_and_index(IMM5.get(word)) else {
        return cx.illegal(word);
    };
    let (destination, source) = (rd(word), rn(word));
    let imm4 = IMM4.get(word);
    if OP.is_set(word) {
        if !wide {
            return cx.illegal(word);
        }
        let value = element(&read(cx, source), size, imm4.wrapping_shr(size));
        let merged = with_element(read(cx, destination), size, index, value);
        write(cx, destination, merged);
        return Exit::Next;
    }
    match imm4 {
        COPY_DUP_ELEMENT => duplicate_element(cx, word, (size, index)),
        COPY_DUP_GENERAL => {
            if size == SIZE_DOUBLE && !wide {
                return cx.illegal(word);
            }
            let value = cx.regs.xr(source);
            write_vector(cx, destination, wide, duplicate(size, value));
            Exit::Next
        }
        COPY_INS_GENERAL => {
            if !wide {
                return cx.illegal(word);
            }
            let merged = with_element(read(cx, destination), size, index, cx.regs.xr(source));
            write(cx, destination, merged);
            Exit::Next
        }
        COPY_SMOV => signed_move(cx, word, (size, index)),
        COPY_UMOV => unsigned_move(cx, word, (size, index)),
        _ => cx.illegal(word),
    }
}

fn duplicate_element<M: Memory>(cx: &mut Context<'_, M>, word: u32, position: (u32, u32)) -> Exit {
    let (size, index) = position;
    let wide = WIDE.is_set(word);
    if size == SIZE_DOUBLE && !wide {
        return cx.illegal(word);
    }
    let value = element(&read(cx, rn(word)), size, index);
    write_vector(cx, rd(word), wide, duplicate(size, value));
    Exit::Next
}

fn signed_move<M: Memory>(cx: &mut Context<'_, M>, word: u32, position: (u32, u32)) -> Exit {
    let (size, index) = position;
    let wide = WIDE.is_set(word);
    if size == SIZE_DOUBLE || (size == SIZE_WORD && !wide) {
        return cx.illegal(word);
    }
    let value = sign_extend(element(&read(cx, rn(word)), size, index), element_bits(size));
    cx.regs.set_r(wide, rd(word), value);
    Exit::Next
}

fn unsigned_move<M: Memory>(cx: &mut Context<'_, M>, word: u32, position: (u32, u32)) -> Exit {
    let (size, index) = position;
    if WIDE.is_set(word) != (size == SIZE_DOUBLE) {
        return cx.illegal(word);
    }
    let value = element(&read(cx, rn(word)), size, index);
    cx.regs.set_x(rd(word), value);
    Exit::Next
}

fn byte_mask(imm8: u32) -> u64 {
    let mut result = 0_u64;
    let mut bit = 0;
    while bit < IMM8_BITS {
        if imm8.wrapping_shr(bit) & 1 != 0 {
            result |= ONES_8.wrapping_shl(bit.wrapping_mul(IMM8_BITS));
        }
        bit = bit.wrapping_add(1);
    }
    result
}

#[must_use]
pub fn expand_modified_immediate(op: bool, cmode: u32, imm8: u32, wide: bool) -> Option<u64> {
    let value = u64::from(imm8);
    let group = cmode.wrapping_shr(CMODE_GROUP_SHIFT);
    let odd = cmode & CMODE_LOW_BIT != 0;
    Some(match group {
        GROUP_WORD_0 => replicate(value, BITS_WORD),
        GROUP_WORD_8 => replicate(value.wrapping_shl(SHIFT_8), BITS_WORD),
        GROUP_WORD_16 => replicate(value.wrapping_shl(SHIFT_16), BITS_WORD),
        GROUP_WORD_24 => replicate(value.wrapping_shl(SHIFT_24), BITS_WORD),
        GROUP_HALF_0 => replicate(value, BITS_HALF),
        GROUP_HALF_8 => replicate(value.wrapping_shl(SHIFT_8), BITS_HALF),
        GROUP_SHIFTING_ONES => {
            if odd {
                replicate(value.wrapping_shl(SHIFT_16) | ONES_16, BITS_WORD)
            } else {
                replicate(value.wrapping_shl(SHIFT_8) | ONES_8, BITS_WORD)
            }
        }
        _ if !odd && !op => replicate(value, BITS_BYTE),
        _ if !odd => byte_mask(imm8),
        _ if !op => replicate(expand_immediate(SINGLE, imm8), BITS_WORD),
        _ if wide => expand_immediate(DOUBLE, imm8),
        _ => return None,
    })
}

fn immediate_half(current: u64, immediate: u64, (combines, op, inverts): (bool, bool, bool)) -> u64 {
    if combines {
        if op { current & !immediate } else { current | immediate }
    } else if inverts {
        !immediate
    } else {
        immediate
    }
}

fn modified_immediate<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if HALF_PRECISION.is_set(word) {
        return cx.illegal(word);
    }
    let wide = WIDE.is_set(word);
    let op = OP.is_set(word);
    let cmode = CMODE.get(word);
    let imm8 = IMM8_HIGH.get(word).wrapping_shl(IMM8_HIGH_SHIFT) | IMM8_LOW.get(word);
    let Some(expanded) = expand_modified_immediate(op, cmode, imm8, wide) else {
        return cx.illegal(word);
    };
    let destination = rd(word);
    let current = read(cx, destination);
    let combines = cmode & CMODE_LOW_BIT == 1 && cmode < CMODE_MSL_FIRST;
    let inverts = op && cmode < CMODE_MOVI_64;
    let result = [
        immediate_half(current[0], expanded, (combines, op, inverts)),
        immediate_half(current[1], expanded, (combines, op, inverts)),
    ];
    write_vector(cx, destination, wide, result);
    Exit::Next
}

fn logical_half(kind: u32, n: u64, m: u64, current: u64) -> u64 {
    match kind {
        LOGICAL_AND => n & m,
        LOGICAL_BIC => n & !m,
        LOGICAL_ORR => n | m,
        LOGICAL_ORN => n | !m,
        LOGICAL_EOR => n ^ m,
        LOGICAL_BSL => m ^ ((m ^ n) & current),
        LOGICAL_BIT => current ^ ((current ^ n) & m),
        _ => current ^ ((current ^ n) & !m),
    }
}

fn logical<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let destination = rd(word);
    let n = read(cx, rn(word));
    let m = read(cx, rm(word));
    let current = read(cx, destination);
    let kind = u32::from(OP.is_set(word)).wrapping_shl(LOGICAL_OP_SHIFT) | LOGICAL_KIND.get(word);
    let result = [logical_half(kind, n[0], m[0], current[0]), logical_half(kind, n[1], m[1], current[1])];
    write_vector(cx, destination, WIDE.is_set(word), result);
    Exit::Next
}

fn table_lookup<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if SIZE.get(word) != 0 {
        return cx.illegal(word);
    }
    let registers = TABLE_LENGTH.get(word).wrapping_add(1);
    let mut table = [0_u8; TABLE_BYTES];
    let mut index = 0;
    while index < registers {
        let bytes = to_bytes(read(cx, rn(word).wrapping_add(index) & REGISTER_MASK));
        let start = (index.wrapping_mul(QUAD_BYTES_PER_REGISTER)) as usize;
        table[start..start.wrapping_add(QUAD_BYTES)].copy_from_slice(&bytes);
        index = index.wrapping_add(1);
    }
    let indexes = to_bytes(read(cx, rm(word)));
    let destination = rd(word);
    let mut result = if TABLE_EXTENDS.is_set(word) { to_bytes(read(cx, destination)) } else { [0; QUAD_BYTES] };
    let limit = registers.wrapping_mul(QUAD_BYTES_PER_REGISTER);
    let mut lane = 0;
    while lane < QUAD_BYTES {
        if u32::from(indexes[lane]) < limit {
            result[lane] = table[usize::from(indexes[lane])];
        }
        lane = lane.wrapping_add(1);
    }
    write_vector(cx, destination, WIDE.is_set(word), from_bytes(result));
    Exit::Next
}

fn permute<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let wide = WIDE.is_set(word);
    let size = SIZE.get(word);
    let opcode = PERMUTE_OPCODE.get(word);
    if opcode & PERMUTE_KIND_MASK == 0 || (size == SIZE_DOUBLE && !wide) {
        return cx.illegal(word);
    }
    let (n, m) = (read(cx, rn(word)), read(cx, rm(word)));
    let result = permute_sized(size, opcode, wide, &n, &m);
    write_vector(cx, rd(word), wide, result);
    Exit::Next
}

#[must_use]
pub fn permute_sized(size: u32, opcode: u32, wide: bool, n: &Quad, m: &Quad) -> Quad {
    let kind = match opcode & PERMUTE_KIND_MASK {
        PERMUTE_UNZIP => Permute::Unzip,
        PERMUTE_TRANSPOSE => Permute::Transpose,
        _ => Permute::Zip,
    };
    swar::permute(kind, opcode.wrapping_shr(PERMUTE_PART_SHIFT) != 0, size, wide, (n, m))
}

#[must_use]
pub fn extract_bytes(wide: bool, position: u32, n: Quad, m: Quad) -> Quad {
    let low = to_bytes(n);
    let high = to_bytes(m);
    let bytes = if wide { QUAD_BYTES_PER_REGISTER } else { NARROW_BYTES };
    let mut result = [0_u8; QUAD_BYTES];
    let mut index = 0;
    while index < bytes {
        let source = position.wrapping_add(index);
        result[index as usize] =
            if source < bytes { low[source as usize] } else { high[source.wrapping_sub(bytes) as usize] };
        index = index.wrapping_add(1);
    }
    from_bytes(result)
}

fn extract<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let wide = WIDE.is_set(word);
    let position = IMM4.get(word);
    if SIZE.get(word) != 0 || (!wide && position >= EXTRACT_NARROW_LIMIT) {
        return cx.illegal(word);
    }
    let result = extract_bytes(wide, position, read(cx, rn(word)), read(cx, rm(word)));
    write_vector(cx, rd(word), wide, result);
    Exit::Next
}
