use crate::masks::CONDITION_MASKS;
use crate::op::{Decoded, Kind, Op, RETURN_FORM};
use crate::slots::{TPIDR_SLOT, is_stack_or_zero, word_size, zero_form};
use kwemu_state::field::{Bit, Field, RD, RN, SF, low_byte, sign_extend};

const BRANCH_IMM26: Field = Field::new(25, 0);
const BRANCH_IMM26_BITS: u32 = 28;
const COMPARE_IMM19: Field = Field::new(23, 5);
const COMPARE_IMM19_BITS: u32 = 21;
const TEST_IMM14: Field = Field::new(18, 5);
const TEST_IMM14_BITS: u32 = 16;
const TEST_BIT_LOW: Field = Field::new(23, 19);
const TEST_BIT_HIGH_SHIFT: u32 = 5;
const INSTRUCTION_ALIGNMENT_BITS: u32 = 2;
const LINK: Bit = Bit::new(31);
const NON_ZERO: Bit = Bit::new(24);
const CONDITION: Field = Field::new(3, 0);
const CONDITION_RESERVED_LOW: Bit = Bit::new(4);
const CONDITION_MASK_HIGH_SHIFT: u32 = 8;
const SYSTEM_READ: Bit = Bit::new(21);
const SYSTEM_OP0: Field = Field::new(20, 19);
const SYSTEM_OP1: Field = Field::new(18, 16);
const SYSTEM_CRN: Field = Field::new(15, 12);
const SYSTEM_CRM: Field = Field::new(11, 8);
const SYSTEM_OP2: Field = Field::new(7, 5);
const SYSTEM_RESERVED_MID: Field = Field::new(23, 22);
const BRANCH_REGISTER_OPC: Field = Field::new(24, 21);
const BRANCH_REGISTER_FIXED_MASK: u32 = 0x001f_fc1f;
const BRANCH_REGISTER_FIXED: u32 = 0x001f_0000;
const OP0_HINT: u32 = 0;
const OP1_USER: u32 = 3;
const CRN_HINT: u32 = 2;
const CRN_BARRIER: u32 = 3;
const OP2_ISB: u32 = 6;
const OP2_DSB: u32 = 4;
const OP2_DMB: u32 = 5;
const OP0_SYSTEM_REGISTER: u32 = 3;
const CRN_THREAD: u32 = 13;
const CRM_THREAD: u32 = 0;
const OP2_THREAD_POINTER: u32 = 2;
const OPC_BR: u32 = 0;
const OPC_BLR: u32 = 1;
const OPC_RET: u32 = 2;

fn target(pc: u64, field: u32, width: u32) -> u64 {
    pc.wrapping_add(sign_extend(u64::from(field) << INSTRUCTION_ALIGNMENT_BITS, width))
}

pub fn terminal_generic(word: u32, pc: u64) -> Decoded {
    Decoded::generic(word, pc, true)
}

pub fn branch_immediate(word: u32, pc: u64) -> Decoded {
    let kind = if LINK.is_set(word) { Kind::Bl } else { Kind::B };
    Decoded::terminal(Op { imm: target(pc, BRANCH_IMM26.get(word), BRANCH_IMM26_BITS), ..Op::of(kind) })
}

pub fn compare_branch(word: u32, pc: u64) -> Decoded {
    Decoded::terminal(Op {
        a: zero_form(RD.get(word)),
        d: u8::from(NON_ZERO.is_set(word)),
        e: word_size(SF.is_set(word)),
        imm: target(pc, COMPARE_IMM19.get(word), COMPARE_IMM19_BITS),
        ..Op::of(Kind::Cbz)
    })
}

pub fn test_branch(word: u32, pc: u64) -> Decoded {
    let bit = (SF.value(word) << TEST_BIT_HIGH_SHIFT) | TEST_BIT_LOW.get(word);
    Decoded::terminal(Op {
        a: zero_form(RD.get(word)),
        d: low_byte(bit),
        e: u8::from(NON_ZERO.is_set(word)),
        imm: target(pc, TEST_IMM14.get(word), TEST_IMM14_BITS),
        ..Op::of(Kind::Tbz)
    })
}

pub fn conditional_branch(word: u32, pc: u64) -> Decoded {
    if CONDITION_RESERVED_LOW.is_set(word) {
        return terminal_generic(word, pc);
    }
    let mask = u32::from(CONDITION_MASKS[CONDITION.get(word) as usize]);
    Decoded::terminal(Op {
        d: low_byte(mask),
        e: low_byte(mask >> CONDITION_MASK_HIGH_SHIFT),
        imm: target(pc, COMPARE_IMM19.get(word), COMPARE_IMM19_BITS),
        ..Op::of(Kind::Bcond)
    })
}

pub fn system(word: u32, pc: u64, multi_cpu: bool) -> Decoded {
    if SYSTEM_RESERVED_MID.get(word) != 0 {
        return terminal_generic(word, pc);
    }
    let read = SYSTEM_READ.is_set(word);
    let (op0, op1, crn) = (SYSTEM_OP0.get(word), SYSTEM_OP1.get(word), SYSTEM_CRN.get(word));
    let (crm, op2, rt) = (SYSTEM_CRM.get(word), SYSTEM_OP2.get(word), RD.get(word));
    if op0 == OP0_HINT && !read && op1 == OP1_USER && is_stack_or_zero(rt) {
        if crn == CRN_HINT {
            return Decoded::nop();
        }
        if crn == CRN_BARRIER && op2 == OP2_ISB {
            return terminal_generic(word, pc);
        }
        if crn == CRN_BARRIER && (op2 == OP2_DSB || op2 == OP2_DMB) && !multi_cpu {
            return Decoded::nop();
        }
    }
    let thread_pointer = op0 == OP0_SYSTEM_REGISTER
        && op1 == OP1_USER
        && crn == CRN_THREAD
        && crm == CRM_THREAD
        && op2 == OP2_THREAD_POINTER;
    if !thread_pointer {
        return Decoded::generic(word, pc, false);
    }
    let general = zero_form(rt);
    match (read, is_stack_or_zero(rt)) {
        (true, true) => Decoded::nop(),
        (true, false) => Decoded::mov(general, TPIDR_SLOT, u64::MAX),
        (false, _) => Decoded::mov(TPIDR_SLOT, general, u64::MAX),
    }
}

pub fn branch_register(word: u32, pc: u64) -> Decoded {
    if word & BRANCH_REGISTER_FIXED_MASK != BRANCH_REGISTER_FIXED {
        return terminal_generic(word, pc);
    }
    let register = zero_form(RN.get(word));
    match BRANCH_REGISTER_OPC.get(word) {
        OPC_BR => Decoded::terminal(Op { b: register, ..Op::of(Kind::Br) }),
        OPC_RET => Decoded::terminal(Op { b: register, d: RETURN_FORM, ..Op::of(Kind::Br) }),
        OPC_BLR => Decoded::terminal(Op { b: register, ..Op::of(Kind::Blr) }),
        _ => terminal_generic(word, pc),
    }
}
