use crate::op::{Decoded, Kind, Op};
use crate::slots::{data_mask, is_stack_or_zero, stack_form, word_size, zero_form};
use kwemu_state::arith::bitfield_shifts;
use kwemu_state::field::{
    BYTE_BITS, Bit, Field, IMMR, IMMS, OPC, RD, RM, RN, SETS_FLAGS, SF, SUBTRACT, low_byte, sign_extend,
};
use kwemu_state::operand::decode_bit_masks;

const PC_RELATIVE_PAGE: Bit = Bit::new(31);
const PC_RELATIVE_HIGH: Field = Field::new(23, 5);
const PC_RELATIVE_LOW: Field = Field::new(30, 29);
const PC_RELATIVE_LOW_BITS: u32 = 2;
const PC_RELATIVE_BITS: u32 = 21;
const PAGE_SHIFT: u32 = 12;
const PAGE_OFFSET_MASK: u64 = (1 << PAGE_SHIFT) - 1;
const ADDSUB_IMM12: Field = Field::new(21, 10);
const ADDSUB_SHIFT12: Bit = Bit::new(22);
const LOGICAL_N: Bit = Bit::new(22);
const MOVE_WIDE_HALF: Field = Field::new(22, 21);
const MOVE_WIDE_IMM16: Field = Field::new(20, 5);
const MOVE_WIDE_HALF_BITS: u32 = 16;
const MOVE_WIDE_HALVES_IN_WORD: u32 = 2;
const IMM16_MASK: u64 = 0xffff;
const BITFIELD_N: Bit = Bit::new(22);
const EXTR_LSB: Field = Field::new(15, 10);
const EXTR_RESERVED: Bit = Bit::new(21);
const EXTR_N: Bit = Bit::new(22);
const DATASIZE_32: u32 = 32;
const DATASIZE_64: u32 = 64;
const WORD_FIELD_LIMIT: u32 = 32;
const LOGIC_AND_MASK_BIT: u8 = 1;
const LOGIC_AND_XOR_MASK: u8 = 3;
const LOGIC_XOR_MASK: u8 = 2;
const OPC_AND: u32 = 0;
const OPC_ORR: u32 = 1;
const OPC_ANDS: u32 = 3;
const OPC_RESERVED_BITFIELD: u32 = 3;
const OPC_MOVN: u32 = 0;
const OPC_RESERVED_MOVE: u32 = 1;
const OPC_MOVZ: u32 = 2;
const OPC_SBFM: u32 = 0;
const OPC_BFM: u32 = 1;

fn generic(word: u32, pc: u64) -> Decoded {
    Decoded::generic(word, pc, false)
}

pub fn pc_relative_target(word: u32, pc: u64) -> u64 {
    let packed = (u64::from(PC_RELATIVE_HIGH.get(word)) << PC_RELATIVE_LOW_BITS)
        | u64::from(PC_RELATIVE_LOW.get(word));
    let offset = sign_extend(packed, PC_RELATIVE_BITS);
    if PC_RELATIVE_PAGE.is_set(word) {
        (pc & !PAGE_OFFSET_MASK).wrapping_add(offset << PAGE_SHIFT)
    } else {
        pc.wrapping_add(offset)
    }
}

pub fn pc_relative(word: u32, pc: u64) -> Decoded {
    let rd = RD.get(word);
    if is_stack_or_zero(rd) {
        return Decoded::nop();
    }
    Decoded::movi(zero_form(rd), pc_relative_target(word, pc))
}

pub fn add_subtract(word: u32) -> Decoded {
    let is_64_bit = SF.is_set(word);
    let subtract = SUBTRACT.is_set(word);
    let rd = RD.get(word);
    let mut immediate = u64::from(ADDSUB_IMM12.get(word));
    if ADDSUB_SHIFT12.is_set(word) {
        immediate <<= PAGE_SHIFT;
    }
    if !SETS_FLAGS.is_set(word) {
        let value = if subtract { immediate.wrapping_neg() } else { immediate };
        return Decoded::new(Op {
            a: stack_form(rd),
            b: stack_form(RN.get(word)),
            d: word_size(is_64_bit),
            imm: value,
            ..Op::of(Kind::AddI)
        });
    }
    let operand = immediate << word_size(is_64_bit);
    Decoded::new(Op {
        a: zero_form(rd),
        b: stack_form(RN.get(word)),
        d: word_size(is_64_bit),
        e: u8::from(subtract),
        f: u8::from(!is_stack_or_zero(rd)),
        imm: if subtract { !operand } else { operand },
        ..Op::of(Kind::AddsI)
    })
}

pub fn logical(word: u32, pc: u64) -> Decoded {
    let is_64_bit = SF.is_set(word);
    let n = LOGICAL_N.value(word);
    if !is_64_bit && n == 1 {
        return generic(word, pc);
    }
    let datasize = if is_64_bit { DATASIZE_64 } else { DATASIZE_32 };
    let Some(masks) = decode_bit_masks(n, IMMS.get(word), IMMR.get(word), true, datasize) else {
        return generic(word, pc);
    };
    let immediate = masks.wmask;
    let (rd, rn, opc) = (RD.get(word), RN.get(word), OPC.get(word));
    if opc == OPC_ANDS {
        return Decoded::new(Op {
            a: zero_form(rd),
            b: zero_form(rn),
            d: word_size(is_64_bit),
            f: u8::from(!is_stack_or_zero(rd)),
            imm: immediate,
            ..Op::of(Kind::AndsI)
        });
    }
    if is_stack_or_zero(rn) {
        return Decoded::movi(stack_form(rd), if opc == OPC_AND { 0 } else { immediate });
    }
    let selector = match opc {
        OPC_AND => LOGIC_AND_MASK_BIT,
        OPC_ORR => LOGIC_AND_XOR_MASK,
        _ => LOGIC_XOR_MASK,
    };
    Decoded::new(Op {
        a: stack_form(rd),
        b: zero_form(rn),
        d: word_size(is_64_bit),
        e: selector,
        imm: immediate,
        ..Op::of(Kind::LogicI)
    })
}

pub fn move_wide(word: u32, pc: u64) -> Decoded {
    let is_64_bit = SF.is_set(word);
    let half = MOVE_WIDE_HALF.get(word);
    let opc = OPC.get(word);
    if (!is_64_bit && half >= MOVE_WIDE_HALVES_IN_WORD) || opc == OPC_RESERVED_MOVE {
        return generic(word, pc);
    }
    let rd = RD.get(word);
    if is_stack_or_zero(rd) {
        return Decoded::nop();
    }
    let shift = half * MOVE_WIDE_HALF_BITS;
    let imm16 = u64::from(MOVE_WIDE_IMM16.get(word));
    let destination = zero_form(rd);
    match opc {
        OPC_MOVN => Decoded::movi(destination, !(imm16 << shift) & data_mask(is_64_bit)),
        OPC_MOVZ => Decoded::movi(destination, imm16 << shift),
        _ => Decoded::new(Op {
            a: destination,
            d: low_byte(shift),
            e: low_byte(MOVE_WIDE_IMM16.get(word)),
            f: low_byte(MOVE_WIDE_IMM16.get(word) >> BYTE_BITS),
            imm: !(IMM16_MASK << shift) & data_mask(is_64_bit),
            ..Op::of(Kind::Movk)
        }),
    }
}

pub fn bitfield(word: u32, pc: u64) -> Decoded {
    let is_64_bit = SF.is_set(word);
    let opc = OPC.get(word);
    let (rotation, last_bit) = (IMMR.get(word), IMMS.get(word));
    let reserved = opc == OPC_RESERVED_BITFIELD || is_64_bit != BITFIELD_N.is_set(word);
    if reserved || (!is_64_bit && (rotation >= WORD_FIELD_LIMIT || last_bit >= WORD_FIELD_LIMIT)) {
        return generic(word, pc);
    }
    let rd = RD.get(word);
    if is_stack_or_zero(rd) {
        return Decoded::nop();
    }
    let shifts = bitfield_shifts(is_64_bit, rotation, last_bit);
    let (source, destination) = (zero_form(RN.get(word)), zero_form(rd));
    let ubfm = Op {
        a: destination,
        b: source,
        d: low_byte(shifts.left),
        e: low_byte(shifts.right),
        f: low_byte(shifts.rotate),
        ..Op::of(Kind::Ubfm)
    };
    Decoded::new(match opc {
        OPC_SBFM => Op { kind: Kind::Sbfm, g: word_size(is_64_bit), ..ubfm },
        OPC_BFM => Op { kind: Kind::Bfm, g: word_size(is_64_bit), imm: shifts.field, ..ubfm },
        _ => ubfm,
    })
}

pub fn extract(word: u32, pc: u64) -> Decoded {
    let is_64_bit = SF.is_set(word);
    let lsb = EXTR_LSB.get(word);
    let reserved = OPC.get(word) != 0 || EXTR_RESERVED.is_set(word) || EXTR_N.is_set(word) != is_64_bit;
    if reserved || (!is_64_bit && lsb >= WORD_FIELD_LIMIT) {
        return generic(word, pc);
    }
    let rd = RD.get(word);
    if is_stack_or_zero(rd) {
        return Decoded::nop();
    }
    let rm = zero_form(RM.get(word));
    if lsb == 0 {
        return Decoded::mov(zero_form(rd), rm, data_mask(is_64_bit));
    }
    Decoded::new(Op {
        a: zero_form(rd),
        b: zero_form(RN.get(word)),
        c: rm,
        d: low_byte(lsb),
        e: word_size(is_64_bit),
        ..Op::of(Kind::Extr)
    })
}
