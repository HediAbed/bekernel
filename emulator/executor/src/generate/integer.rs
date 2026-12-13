use crate::encode::Regs;
use crate::encode::integer::{
    Arith, add_sub_carry, add_sub_extended, add_sub_imm, add_sub_shifted, bitfield, conditional_compare,
    conditional_select, crc32, divide, extract, logical_imm, logical_shifted, move_wide, multiply_add,
    multiply_high, multiply_long, one_source, pc_relative, variable_shift,
};
use crate::generate::registers::{STACK, scratch, source};
use crate::rng::{Rng, Span};

pub type Generator = fn(&mut Rng) -> Vec<u32>;

const WIDE_ONE_IN_FIVE_NARROW: u64 = 5;
const STACK_DESTINATION_ONE_IN: u64 = 24;
const IMMEDIATE_SMALL: Span = Span::new(0, 64);
const IMMEDIATE_ANY: Span = Span::new(0, 4095);
const IMMEDIATE_SMALL_ONE_IN: u64 = 3;
const SHIFTED_IMMEDIATE_ONE_IN: u64 = 9;
const ELEMENT_LENGTHS_WIDE: Span = Span::new(1, 6);
const ELEMENT_LENGTHS_NARROW: Span = Span::new(1, 5);
const SIX_BITS: u32 = 0x3f;
const WIDE_ELEMENT_LENGTH: u32 = 6;
const HALF_WORDS_WIDE: Span = Span::new(0, 3);
const HALF_WORDS_NARROW: Span = Span::new(0, 1);
const MOVE_OPCODES: [u32; 3] = [0, 2, 3];
const LOGICAL_OPCODES: Span = Span::new(0, 3);
const BITFIELD_OPCODES: [u32; 3] = [0, 1, 2];
const SHIFT_KINDS_ARITHMETIC: Span = Span::new(0, 2);
const SHIFT_KINDS_LOGICAL: Span = Span::new(0, 3);
const EXTEND_OPTIONS: Span = Span::new(0, 7);
const EXTEND_AMOUNTS: Span = Span::new(0, 4);
const CONDITIONS: Span = Span::new(0, 15);
const NZCV_VALUES: Span = Span::new(0, 15);
const FIVE_BIT_IMMEDIATE: Span = Span::new(0, 31);
const SELECT_VARIANTS: [(u32, u32); 4] = [(0, 0), (0, 1), (1, 0), (1, 1)];
const VARIABLE_SHIFT_KINDS: Span = Span::new(0, 3);
const ONE_SOURCE_WIDE: [u32; 6] = [0, 1, 2, 3, 4, 5];
const ONE_SOURCE_NARROW: [u32; 5] = [0, 1, 2, 4, 5];
const CRC_SIZES: Span = Span::new(0, 3);
const PC_RELATIVE_WORDS: Span = Span::new(0, 255);
const PAGE_RELATIVE: Span = Span::new(0, 7);
const HALFWORD_BITS: u32 = 16;
const WORD_BYTES: i64 = 4;

#[derive(Clone, Copy, Debug)]
enum Multiplication {
    Add,
    Long,
    High,
}

const MULTIPLICATIONS: [(Multiplication, u32); 3] =
    [(Multiplication::Add, 1), (Multiplication::Long, 1), (Multiplication::High, 1)];

pub const FAMILIES: [(Generator, u32); 18] = [
    (add_sub_immediate, 8),
    (logical_immediate, 4),
    (move_immediate, 4),
    (address, 2),
    (bit_field, 4),
    (extract_bits, 2),
    (add_sub_register, 6),
    (add_sub_extended_register, 3),
    (logical_register, 5),
    (carry, 3),
    (compare, 4),
    (select, 5),
    (shift_by_register, 3),
    (division, 2),
    (multiply, 4),
    (one_operand, 3),
    (checksum, 1),
    (flags_from_register, 2),
];

fn wide(rng: &mut Rng) -> bool {
    !rng.chance(WIDE_ONE_IN_FIVE_NARROW)
}

fn immediate12(rng: &mut Rng) -> u32 {
    if rng.chance(IMMEDIATE_SMALL_ONE_IN) { rng.within(IMMEDIATE_ANY) } else { rng.within(IMMEDIATE_SMALL) }
}

fn bitmask(rng: &mut Rng, wide: bool) -> (u32, u32, u32) {
    let spans = if wide { ELEMENT_LENGTHS_WIDE } else { ELEMENT_LENGTHS_NARROW };
    let length = rng.within(spans);
    let size = 1_u32 << length;
    let ones = rng.within(Span::new(1, size - 1));
    let rotate = rng.within(Span::new(0, size - 1));
    let prefix = (SIX_BITS << (length + 1)) & SIX_BITS;
    (u32::from(length == WIDE_ELEMENT_LENGTH), rotate, prefix | (ones - 1))
}

fn add_sub_immediate(rng: &mut Rng) -> Vec<u32> {
    if rng.chance(STACK_DESTINATION_ONE_IN) {
        let arith = Arith { wide: true, subtract: rng.flip(), flags: false };
        return vec![add_sub_imm(arith, false, rng.within(IMMEDIATE_SMALL), Regs::two(STACK, STACK))];
    }
    let flags = rng.flip();
    let r = Regs::two(source(rng), source(rng));
    let arith = Arith { wide: wide(rng), subtract: rng.flip(), flags };
    let shifted = rng.chance(SHIFTED_IMMEDIATE_ONE_IN);
    vec![add_sub_imm(arith, shifted, immediate12(rng), r)]
}

fn logical_immediate(rng: &mut Rng) -> Vec<u32> {
    let width64 = wide(rng);
    let opcode = rng.within(LOGICAL_OPCODES);
    let rd = if opcode == LOGICAL_OPCODES.high { source(rng) } else { scratch(rng) };
    vec![logical_imm(width64, opcode, bitmask(rng, width64), Regs::two(rd, source(rng)))]
}

fn move_immediate(rng: &mut Rng) -> Vec<u32> {
    let width64 = wide(rng);
    let halves = if width64 { HALF_WORDS_WIDE } else { HALF_WORDS_NARROW };
    let immediate = rng.next_u32() >> (u32::BITS - HALFWORD_BITS);
    vec![move_wide(width64, rng.pick(&MOVE_OPCODES), rng.within(halves), immediate, scratch(rng))]
}

fn address(rng: &mut Rng) -> Vec<u32> {
    if rng.flip() {
        let words = i64::from(rng.within(PC_RELATIVE_WORDS));
        vec![pc_relative(false, words * WORD_BYTES - i64::from(PC_RELATIVE_WORDS.high), scratch(rng))]
    } else {
        let pages = i64::from(rng.within(PAGE_RELATIVE));
        vec![pc_relative(true, pages, scratch(rng))]
    }
}

fn bit_field(rng: &mut Rng) -> Vec<u32> {
    let width64 = wide(rng);
    let limit = if width64 { SIX_BITS } else { SIX_BITS >> 1 };
    let fields = (rng.within(Span::new(0, limit)), rng.within(Span::new(0, limit)));
    vec![bitfield(width64, rng.pick(&BITFIELD_OPCODES), fields, Regs::two(source(rng), source(rng)))]
}

fn extract_bits(rng: &mut Rng) -> Vec<u32> {
    let width64 = wide(rng);
    let limit = if width64 { SIX_BITS } else { SIX_BITS >> 1 };
    let r = Regs::new(source(rng), source(rng), source(rng));
    vec![extract(width64, rng.within(Span::new(0, limit)), r)]
}

fn shift_amount(rng: &mut Rng, width64: bool) -> u32 {
    let limit = if width64 { SIX_BITS } else { SIX_BITS >> 1 };
    rng.within(Span::new(0, limit))
}

fn add_sub_register(rng: &mut Rng) -> Vec<u32> {
    let width64 = wide(rng);
    let flags = rng.flip();
    let shift = (rng.within(SHIFT_KINDS_ARITHMETIC), shift_amount(rng, width64));
    let r = Regs::new(source(rng), source(rng), source(rng));
    vec![add_sub_shifted(Arith { wide: width64, subtract: rng.flip(), flags }, shift, r)]
}

fn add_sub_extended_register(rng: &mut Rng) -> Vec<u32> {
    let flags = rng.flip();
    let extend = (rng.within(EXTEND_OPTIONS), rng.within(EXTEND_AMOUNTS));
    let first = if flags { source(rng) } else { scratch(rng) };
    let r = Regs::new(first, source(rng), source(rng));
    vec![add_sub_extended(Arith { wide: wide(rng), subtract: rng.flip(), flags }, extend, r)]
}

fn logical_register(rng: &mut Rng) -> Vec<u32> {
    let width64 = wide(rng);
    let shift = (rng.within(SHIFT_KINDS_LOGICAL), shift_amount(rng, width64));
    let r = Regs::new(source(rng), source(rng), source(rng));
    vec![logical_shifted(width64, rng.within(LOGICAL_OPCODES), rng.flip(), shift, r)]
}

fn carry(rng: &mut Rng) -> Vec<u32> {
    let r = Regs::new(source(rng), source(rng), source(rng));
    vec![add_sub_carry(Arith { wide: wide(rng), subtract: rng.flip(), flags: rng.flip() }, r)]
}

fn compare(rng: &mut Rng) -> Vec<u32> {
    let operands = (rng.within(CONDITIONS), rng.within(NZCV_VALUES));
    let immediate = rng.flip();
    let second = if immediate { rng.within(FIVE_BIT_IMMEDIATE) } else { source(rng) };
    vec![conditional_compare(wide(rng), rng.flip(), immediate, operands, (source(rng), second))]
}

fn select(rng: &mut Rng) -> Vec<u32> {
    let r = Regs::new(source(rng), source(rng), source(rng));
    vec![conditional_select(wide(rng), rng.pick(&SELECT_VARIANTS), rng.within(CONDITIONS), r)]
}

fn shift_by_register(rng: &mut Rng) -> Vec<u32> {
    let r = Regs::new(source(rng), source(rng), source(rng));
    vec![variable_shift(wide(rng), rng.within(VARIABLE_SHIFT_KINDS), r)]
}

fn division(rng: &mut Rng) -> Vec<u32> {
    let r = Regs::new(source(rng), source(rng), source(rng));
    vec![divide(wide(rng), rng.flip(), r)]
}

fn multiply(rng: &mut Rng) -> Vec<u32> {
    let r = Regs::new(source(rng), source(rng), source(rng));
    let word = match rng.weighted(&MULTIPLICATIONS) {
        Multiplication::Add => multiply_add(wide(rng), rng.flip(), r, source(rng)),
        Multiplication::Long => multiply_long(rng.flip(), rng.flip(), r, source(rng)),
        Multiplication::High => multiply_high(rng.flip(), r),
    };
    vec![word]
}

fn one_operand(rng: &mut Rng) -> Vec<u32> {
    let width64 = wide(rng);
    let opcode = if width64 { rng.pick(&ONE_SOURCE_WIDE) } else { rng.pick(&ONE_SOURCE_NARROW) };
    vec![one_source(width64, opcode, Regs::two(source(rng), source(rng)))]
}

fn checksum(rng: &mut Rng) -> Vec<u32> {
    let r = Regs::new(source(rng), source(rng), source(rng));
    vec![crc32(rng.flip(), rng.within(CRC_SIZES), r)]
}

fn flags_from_register(rng: &mut Rng) -> Vec<u32> {
    use crate::encode::system::{SystemRegister, read_system, write_system};
    if rng.flip() {
        vec![read_system(SystemRegister::Nzcv, scratch(rng))]
    } else {
        vec![write_system(SystemRegister::Nzcv, scratch(rng))]
    }
}
