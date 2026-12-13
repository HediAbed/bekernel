use crate::masks::CONDITION_MASKS;
use crate::op::{Decoded, Kind, Op};
use crate::slots::{WORD_SIZE, ZR_SLOT, data_mask, is_stack_or_zero, stack_form, word_size, zero_form};
use kwemu_state::arith;
use kwemu_state::field::{
    Bit, EXTEND_OPTION, Field, LOW_WORD_MASK, OPC, RA, RD, RM, RN, SETS_FLAGS, SF, SUBTRACT, flag, low_byte,
};

const SHIFT_TYPE: Field = Field::new(23, 22);
const SHIFT_AMOUNT: Field = Field::new(15, 10);
const INVERT: Bit = Bit::new(21);
const EXTEND_SHIFT: Field = Field::new(12, 10);
const THREE_SOURCE_OP: Field = Field::new(23, 21);
const THREE_SOURCE_SUBTRACT: Bit = Bit::new(15);
const CONDITION: Field = Field::new(15, 12);
const COMPARE_IMMEDIATE_FORM: Bit = Bit::new(11);
const COMPARE_IMMEDIATE: Field = Field::new(20, 16);
const COMPARE_RESERVED_LOW: Bit = Bit::new(10);
const COMPARE_RESERVED_NZCV: Bit = Bit::new(4);
const COMPARE_DEFAULT_FLAGS: Field = Field::new(3, 0);
const SELECT_RESERVED: Bit = Bit::new(11);
const SELECT_INCREMENT: Bit = Bit::new(10);
const OPCODE2: Field = Field::new(15, 10);
const SOURCE1_RESERVED: Field = Field::new(20, 16);
const WORD_FLAG: u8 = 8;
const LOGIC_FIRST_MASK: u8 = 1;
const LOGIC_BOTH_MASKS: u8 = 3;
const LOGIC_SECOND_MASK: u8 = 2;
const INVERT_FLAG: u8 = 4;
const WRITES_RESULT_FLAG: u8 = 2;
const ADC_WRITES_FLAG: u8 = 4;
const ADC_SETS_FLAGS_FLAG: u8 = 2;
const AMOUNT_LIMIT_32: u32 = 32;
const MAX_EXTEND_SHIFT: u32 = 4;
const SHIFT_LSL: u32 = 0;
const SHIFT_LSR: u32 = 1;
const SHIFT_ASR: u32 = 2;
const OPC_AND: u32 = 0;
const OPC_ORR: u32 = 1;
const OPC_ANDS: u32 = 3;
const THREE_MADD: u32 = 0;
const THREE_SMADDL: u32 = 1;
const THREE_SMULH: u32 = 2;
const THREE_UMADDL: u32 = 5;
const THREE_UMULH: u32 = 6;
const SOURCE1_LAST_OPCODE: u32 = 5;
const SOURCE1_REV_64: u32 = 3;
const SOURCE2_UDIV: u32 = 2;
const SOURCE2_SDIV: u32 = 3;
const SOURCE2_LSLV: u32 = 8;
const SOURCE2_LSRV: u32 = 9;
const SOURCE2_ASRV: u32 = 10;
const SOURCE2_RORV: u32 = 11;
const NZCV_SHIFT: u32 = 16;
const SUBTRACT_COMPARE_SHIFT: u32 = 20;
const IMMEDIATE_COMPARE_SHIFT: u32 = 24;
const SELECT_INCREMENT_SHIFT: u32 = 16;
const SELECT_INVERT_SHIFT: u32 = 17;
const SELECT_WORD_SHIFT: u32 = 18;
const SHIFT_ROR: u32 = 3;

#[derive(Clone, Copy, Debug)]
struct Transform {
    left: u8,
    right: u8,
    mask: u64,
}

fn shift_transform(is_64_bit: bool, shift_type: u32, amount: u32) -> Transform {
    let count = low_byte(amount);
    let full = u64::MAX;
    match (shift_type, is_64_bit) {
        (SHIFT_LSL, _) => Transform { left: count, right: 0, mask: full },
        (SHIFT_LSR, true) => Transform { left: 0, right: count, mask: full >> amount },
        (SHIFT_LSR, false) => {
            Transform { left: WORD_SIZE, right: WORD_SIZE + count, mask: LOW_WORD_MASK >> amount }
        }
        (SHIFT_ASR, true) => Transform { left: 0, right: count, mask: full },
        (SHIFT_ASR, false) => Transform { left: WORD_SIZE, right: WORD_SIZE + count, mask: full },
        _ => Transform { left: 0, right: 0, mask: full },
    }
}

fn extend_transform(option: u32, shift: u32) -> Transform {
    let transform = arith::extend_transform(option, shift);
    Transform { left: low_byte(transform.left), right: low_byte(transform.right), mask: transform.mask }
}

fn generic(word: u32, pc: u64) -> Decoded {
    Decoded::generic(word, pc, false)
}

fn word_flag(is_64_bit: bool) -> u8 {
    flag(!is_64_bit, WORD_FLAG)
}

pub fn logical_shifted(word: u32, pc: u64) -> Decoded {
    let is_64_bit = SF.is_set(word);
    let amount = SHIFT_AMOUNT.get(word);
    if !is_64_bit && amount >= AMOUNT_LIMIT_32 {
        return generic(word, pc);
    }
    let opc = OPC.get(word);
    let invert = flag(INVERT.is_set(word), INVERT_FLAG);
    let selector = match opc {
        OPC_AND => LOGIC_FIRST_MASK,
        OPC_ORR => LOGIC_BOTH_MASKS,
        _ => LOGIC_SECOND_MASK,
    };
    let (rd, rn, rm) = (RD.get(word), RN.get(word), RM.get(word));
    let shift_type = SHIFT_TYPE.get(word);
    if shift_type == SHIFT_ROR && amount != 0 {
        if opc == OPC_ANDS {
            return generic(word, pc);
        }
        if is_stack_or_zero(rd) {
            return Decoded::nop();
        }
        return Decoded::new(Op {
            a: zero_form(rd),
            b: zero_form(rn),
            c: zero_form(rm),
            d: low_byte(amount),
            g: selector | invert | word_flag(is_64_bit),
            ..Op::of(Kind::LogicRor)
        });
    }
    let transform = shift_transform(is_64_bit, shift_type, amount);
    let shifted = Op {
        a: zero_form(rd),
        b: zero_form(rn),
        c: zero_form(rm),
        d: transform.left,
        e: transform.right,
        imm: transform.mask,
        ..Op::of(Kind::LogicR)
    };
    if opc == OPC_ANDS {
        let writes = flag(!is_stack_or_zero(rd), WRITES_RESULT_FLAG);
        return Decoded::new(Op { kind: Kind::AndsR, g: writes | invert | word_flag(is_64_bit), ..shifted });
    }
    if is_stack_or_zero(rd) {
        return Decoded::nop();
    }
    if opc == OPC_ORR && !INVERT.is_set(word) && is_stack_or_zero(rn) && amount == 0 {
        return Decoded::mov(zero_form(rd), zero_form(rm), data_mask(is_64_bit));
    }
    Decoded::new(Op { g: selector | invert | word_flag(is_64_bit), ..shifted })
}

pub fn add_subtract_shifted(word: u32, pc: u64) -> Decoded {
    let is_64_bit = SF.is_set(word);
    let shift_type = SHIFT_TYPE.get(word);
    let amount = SHIFT_AMOUNT.get(word);
    if shift_type == SHIFT_ROR || (!is_64_bit && amount >= AMOUNT_LIMIT_32) {
        return generic(word, pc);
    }
    let transform = shift_transform(is_64_bit, shift_type, amount);
    let plain = amount == 0 && shift_type != SHIFT_ASR;
    let rd = RD.get(word);
    let subtract = u8::from(SUBTRACT.is_set(word));
    let operands = Op {
        a: zero_form(rd),
        b: zero_form(RN.get(word)),
        c: zero_form(RM.get(word)),
        d: transform.left,
        e: transform.right,
        imm: transform.mask,
        ..Op::of(Kind::AddsubR)
    };
    if SETS_FLAGS.is_set(word) {
        let writes = flag(!is_stack_or_zero(rd), WRITES_RESULT_FLAG);
        let kind = if plain { Kind::AddsRr } else { Kind::AddsubsR };
        return Decoded::new(Op { kind, g: subtract | writes | word_flag(is_64_bit), ..operands });
    }
    if is_stack_or_zero(rd) {
        return Decoded::nop();
    }
    let kind = if plain { Kind::AddRr } else { Kind::AddsubR };
    Decoded::new(Op { kind, g: subtract | word_flag(is_64_bit), ..operands })
}

pub fn add_subtract_extended(word: u32, pc: u64) -> Decoded {
    let shift = EXTEND_SHIFT.get(word);
    if SHIFT_TYPE.get(word) != 0 || shift > MAX_EXTEND_SHIFT {
        return generic(word, pc);
    }
    let transform = extend_transform(EXTEND_OPTION.get(word), shift);
    let rd = RD.get(word);
    let subtract = u8::from(SUBTRACT.is_set(word));
    let is_64_bit = SF.is_set(word);
    let operands = Op {
        b: stack_form(RN.get(word)),
        c: zero_form(RM.get(word)),
        d: transform.left,
        e: transform.right,
        imm: transform.mask,
        ..Op::of(Kind::AddsubsR)
    };
    if SETS_FLAGS.is_set(word) {
        let writes = flag(!is_stack_or_zero(rd), WRITES_RESULT_FLAG);
        return Decoded::new(Op {
            a: zero_form(rd),
            g: subtract | writes | word_flag(is_64_bit),
            ..operands
        });
    }
    Decoded::new(Op {
        kind: Kind::AddsubR,
        a: stack_form(rd),
        g: subtract | word_flag(is_64_bit),
        ..operands
    })
}

pub fn three_source(word: u32, pc: u64) -> Decoded {
    if OPC.get(word) != 0 {
        return generic(word, pc);
    }
    let is_64_bit = SF.is_set(word);
    let subtract = u8::from(THREE_SOURCE_SUBTRACT.is_set(word));
    let operation = THREE_SOURCE_OP.get(word);
    let rd = RD.get(word);
    let operands =
        Op { a: zero_form(rd), b: zero_form(RN.get(word)), c: zero_form(RM.get(word)), ..Op::of(Kind::Madd) };
    let decoded = match operation {
        THREE_MADD => Op { d: zero_form(RA.get(word)), e: subtract, f: word_size(is_64_bit), ..operands },
        THREE_SMADDL | THREE_UMADDL if is_64_bit => Op {
            kind: Kind::Maddl,
            d: zero_form(RA.get(word)),
            e: subtract,
            f: u8::from(operation == THREE_SMADDL),
            ..operands
        },
        THREE_SMULH if is_64_bit && subtract == 0 => Op { kind: Kind::Smulh, ..operands },
        THREE_UMULH if is_64_bit && subtract == 0 => Op { kind: Kind::Umulh, ..operands },
        _ => return generic(word, pc),
    };
    if is_stack_or_zero(rd) { Decoded::nop() } else { Decoded::new(decoded) }
}

pub fn conditional_compare(word: u32, pc: u64) -> Decoded {
    let reserved =
        !SETS_FLAGS.is_set(word) || COMPARE_RESERVED_LOW.is_set(word) || COMPARE_RESERVED_NZCV.is_set(word);
    if reserved {
        return generic(word, pc);
    }
    let immediate_form = COMPARE_IMMEDIATE_FORM.is_set(word);
    let immediate = if immediate_form { u64::from(COMPARE_IMMEDIATE.get(word)) } else { 0 };
    let packed = u64::from(CONDITION_MASKS[CONDITION.get(word) as usize])
        | (u64::from(COMPARE_DEFAULT_FLAGS.get(word)) << NZCV_SHIFT)
        | (u64::from(SUBTRACT.value(word)) << SUBTRACT_COMPARE_SHIFT)
        | (immediate << IMMEDIATE_COMPARE_SHIFT);
    Decoded::new(Op {
        b: zero_form(RN.get(word)),
        c: if immediate_form { ZR_SLOT } else { zero_form(RM.get(word)) },
        d: word_size(SF.is_set(word)),
        imm: packed,
        ..Op::of(Kind::Ccmp)
    })
}

pub fn conditional_select(word: u32, pc: u64) -> Decoded {
    if SETS_FLAGS.is_set(word) || SELECT_RESERVED.is_set(word) {
        return generic(word, pc);
    }
    let rd = RD.get(word);
    if is_stack_or_zero(rd) {
        return Decoded::nop();
    }
    let packed = u64::from(CONDITION_MASKS[CONDITION.get(word) as usize])
        | (u64::from(SELECT_INCREMENT.value(word)) << SELECT_INCREMENT_SHIFT)
        | (u64::from(SUBTRACT.value(word)) << SELECT_INVERT_SHIFT)
        | (u64::from(!SF.is_set(word)) << SELECT_WORD_SHIFT);
    Decoded::new(Op {
        a: zero_form(rd),
        b: zero_form(RN.get(word)),
        c: zero_form(RM.get(word)),
        imm: packed,
        ..Op::of(Kind::Csel)
    })
}

pub fn add_with_carry(word: u32, pc: u64) -> Decoded {
    if OPCODE2.get(word) != 0 {
        return generic(word, pc);
    }
    let sets_flags = SETS_FLAGS.is_set(word);
    let rd = RD.get(word);
    if is_stack_or_zero(rd) && !sets_flags {
        return Decoded::nop();
    }
    let flags = flag(sets_flags, ADC_SETS_FLAGS_FLAG) | flag(!is_stack_or_zero(rd), ADC_WRITES_FLAG);
    Decoded::new(Op {
        a: zero_form(rd),
        b: zero_form(RN.get(word)),
        c: zero_form(RM.get(word)),
        g: u8::from(SUBTRACT.is_set(word)) | flags | word_flag(SF.is_set(word)),
        ..Op::of(Kind::Adc)
    })
}

pub fn two_or_one_source(word: u32, pc: u64) -> Decoded {
    let is_64_bit = SF.is_set(word);
    let opcode = OPCODE2.get(word);
    let (rd, rn) = (RD.get(word), RN.get(word));
    if SUBTRACT.is_set(word) && !SETS_FLAGS.is_set(word) && SOURCE1_RESERVED.get(word) == 0 {
        if opcode > SOURCE1_LAST_OPCODE || (opcode == SOURCE1_REV_64 && !is_64_bit) {
            return generic(word, pc);
        }
        if is_stack_or_zero(rd) {
            return Decoded::nop();
        }
        return Decoded::new(Op {
            a: zero_form(rd),
            b: zero_form(rn),
            d: low_byte(opcode),
            e: word_size(is_64_bit),
            ..Op::of(Kind::Rev1)
        });
    }
    if SUBTRACT.is_set(word) || SETS_FLAGS.is_set(word) {
        return generic(word, pc);
    }
    let kind = match opcode {
        SOURCE2_UDIV => Kind::Udiv,
        SOURCE2_SDIV => Kind::Sdiv,
        SOURCE2_LSLV => Kind::Lslv,
        SOURCE2_LSRV => Kind::Lsrv,
        SOURCE2_ASRV => Kind::Asrv,
        SOURCE2_RORV => Kind::Rorv,
        _ => return generic(word, pc),
    };
    if is_stack_or_zero(rd) {
        return Decoded::nop();
    }
    Decoded::new(Op {
        a: zero_form(rd),
        b: zero_form(rn),
        c: zero_form(RM.get(word)),
        d: word_size(is_64_bit),
        ..Op::of(kind)
    })
}
