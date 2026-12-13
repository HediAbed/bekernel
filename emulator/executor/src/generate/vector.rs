use crate::encode::Regs;
use crate::encode::vector::{
    crypto_aes, fp_compare, fp_conditional_compare, fp_conditional_select, fp_fused, fp_immediate,
    fp_integer_convert, fp_one_source, fp_two_source, sha3_rax1, sha3_rotate_xor, sha3_three_register,
    simd_across, simd_duplicate, simd_insert_general, simd_modified_immediate, simd_move_to_general,
    simd_permute, simd_shift_immediate, simd_three_same, simd_two_register,
};
use crate::generate::integer::Generator;
use crate::generate::registers::{ANY_VECTOR, scratch, source, vector};
use crate::rng::{Rng, Span};

const FP_TYPES: [u32; 2] = [0, 1];
const DOUBLE_TYPE: u32 = 1;
const SINGLE_TYPE: u32 = 0;
const FIRST_FLOATING_OPCODE: u32 = 0b11000;
const GENERAL_MOVES: [u32; 2] = [6, 7];
const FP_TWO_SOURCE_OPS: Span = Span::new(0, 8);
const FP_ONE_SOURCE_OPS: [u32; 10] = [0, 1, 2, 3, 8, 9, 10, 11, 12, 14];
const FP_CONVERSION_OPS: [u32; 3] = [4, 5, 7];
const FP_COMPARE_BITS: [u32; 4] = [0, 8, 16, 24];
const CONDITIONS: Span = Span::new(0, 15);
const NZCV_VALUES: Span = Span::new(0, 15);
const FP_IMMEDIATE: Span = Span::new(0, 255);
const INTEGER_CONVERSIONS: [(u32, u32); 8] = [(0, 2), (0, 3), (3, 0), (3, 1), (0, 0), (0, 1), (0, 6), (0, 7)];
const FUSED_NEGATIONS: [(bool, bool); 4] = [(false, false), (false, true), (true, false), (true, true)];
const THREE_SAME: [(bool, u32, u32); 20] = [
    (false, 0b10000, 0b1111),
    (true, 0b10000, 0b1111),
    (true, 0b10001, 0b1111),
    (false, 0b00110, 0b1111),
    (true, 0b00110, 0b1111),
    (true, 0b00111, 0b1111),
    (false, 0b10011, 0b0111),
    (false, 0b00011, 0b0101),
    (true, 0b00011, 0b0101),
    (false, 0b01100, 0b0111),
    (true, 0b01101, 0b0111),
    (false, 0b00001, 0b1111),
    (false, 0b00101, 0b1111),
    (false, 0b01000, 0b1111),
    (true, 0b01000, 0b1111),
    (false, 0b11010, 0b1111),
    (true, 0b11011, 0b0011),
    (false, 0b11110, 0b1111),
    (false, 0b11100, 0b0011),
    (true, 0b10110, 0b0110),
];
const TWO_REGISTER: [(bool, u32, u32); 10] = [
    (true, 0b01011, 0b1111),
    (false, 0b01011, 0b1111),
    (false, 0b00101, 0b0001),
    (true, 0b00101, 0b0001),
    (false, 0b00000, 0b0111),
    (false, 0b10010, 0b0111),
    (true, 0b01111, 0b1100),
    (false, 0b01111, 0b1100),
    (false, 0b11101, 0b0011),
    (true, 0b00100, 0b0111),
];
const ACROSS: [(bool, u32); 4] = [(false, 0b11011), (true, 0b01010), (false, 0b01010), (true, 0b11010)];
const MODIFIED_CMODES: Span = Span::new(0, 15);
const IMM8: Span = Span::new(0, 255);
const PERMUTE_OPCODES: [u32; 6] = [1, 2, 3, 5, 6, 7];
const SHIFT_OPCODES: [(bool, u32); 3] = [(false, 0b01010), (false, 0b00000), (true, 0b00000)];
const AES_OPCODES: Span = Span::new(4, 7);
#[derive(Clone, Copy, Debug)]
enum Sha3 {
    Eor3,
    Bcax,
    Rax1,
    Xar,
}

const SHA3_FORMS: [(Sha3, u32); 4] = [(Sha3::Eor3, 1), (Sha3::Bcax, 1), (Sha3::Rax1, 1), (Sha3::Xar, 1)];
const XAR_ROTATES: Span = Span::new(0, 63);
const LANE_SIZES: Span = Span::new(0, 3);
const ACROSS_SIZES: Span = Span::new(0, 2);
const LANE_BYTES: u32 = 16;
#[derive(Clone, Copy, Debug)]
enum Copy {
    Duplicate,
    MoveToGeneral,
    Insert,
}

const COPY_FORMS: [(Copy, u32); 3] = [(Copy::Duplicate, 1), (Copy::MoveToGeneral, 1), (Copy::Insert, 1)];
const LANE_SHIFT_BASE: u32 = 3;

pub const FAMILIES: [(Generator, u32); 17] = [
    (fp_arithmetic, 6),
    (fp_unary, 4),
    (fp_comparison, 3),
    (fp_select, 2),
    (fp_constant, 1),
    (fp_integer, 4),
    (fp_multiply_add, 2),
    (lanes_three_same, 6),
    (lanes_two_register, 4),
    (lanes_across, 2),
    (lanes_copy, 3),
    (lanes_immediate, 2),
    (lanes_permute, 2),
    (lanes_shift, 2),
    (aes, 1),
    (sha3, 1),
    (fp_conditional_compare_group, 1),
];

fn fp_arithmetic(rng: &mut Rng) -> Vec<u32> {
    let r = Regs::new(vector(rng), vector(rng), vector(rng));
    vec![fp_two_source(rng.pick(&FP_TYPES), rng.within(FP_TWO_SOURCE_OPS), r)]
}

fn fp_unary(rng: &mut Rng) -> Vec<u32> {
    let r = Regs::two(vector(rng), vector(rng));
    let opcode = if rng.chance(FP_ONE_SOURCE_OPS.len() as u64) {
        rng.pick(&FP_CONVERSION_OPS)
    } else {
        rng.pick(&FP_ONE_SOURCE_OPS)
    };
    vec![fp_one_source(rng.pick(&FP_TYPES), opcode, r)]
}

fn fp_comparison(rng: &mut Rng) -> Vec<u32> {
    let r = Regs::new(0, vector(rng), vector(rng));
    vec![fp_compare(rng.pick(&FP_TYPES), rng.pick(&FP_COMPARE_BITS), r)]
}

fn fp_select(rng: &mut Rng) -> Vec<u32> {
    let r = Regs::new(vector(rng), vector(rng), vector(rng));
    vec![fp_conditional_select(rng.pick(&FP_TYPES), rng.within(CONDITIONS), r)]
}

fn fp_constant(rng: &mut Rng) -> Vec<u32> {
    vec![fp_immediate(rng.pick(&FP_TYPES), rng.within(FP_IMMEDIATE), vector(rng))]
}

fn fp_integer(rng: &mut Rng) -> Vec<u32> {
    let mode = rng.pick(&INTEGER_CONVERSIONS);
    let general_move = GENERAL_MOVES.contains(&mode.1);
    let to_vector = mode.1 == GENERAL_MOVES[1]
        || mode.1 == INTEGER_CONVERSIONS[0].1
        || mode.1 == INTEGER_CONVERSIONS[1].1;
    let r =
        if to_vector { Regs::two(vector(rng), source(rng)) } else { Regs::two(scratch(rng), vector(rng)) };
    let (width64, fp_type) = if general_move {
        let wide = rng.flip();
        (wide, if wide { DOUBLE_TYPE } else { SINGLE_TYPE })
    } else {
        (rng.flip(), rng.pick(&FP_TYPES))
    };
    vec![fp_integer_convert(width64, fp_type, mode, r)]
}

fn fp_multiply_add(rng: &mut Rng) -> Vec<u32> {
    let r = Regs::new(vector(rng), vector(rng), vector(rng));
    vec![fp_fused(rng.pick(&FP_TYPES), rng.pick(&FUSED_NEGATIONS), r, vector(rng))]
}

fn fp_conditional_compare_group(rng: &mut Rng) -> Vec<u32> {
    let operands = (rng.within(CONDITIONS), rng.within(NZCV_VALUES), rng.flip());
    vec![fp_conditional_compare(rng.pick(&FP_TYPES), operands, vector(rng), vector(rng))]
}

fn lane_shape(rng: &mut Rng, allowed: u32, opcode: u32) -> (bool, u32) {
    loop {
        let size = rng.within(LANE_SIZES);
        if allowed & (1 << size) == 0 {
            continue;
        }
        let floating = opcode >= FIRST_FLOATING_OPCODE;
        let needs_quad = size == LANE_SIZES.high && !floating || floating && size & 1 == 1;
        return (needs_quad || rng.flip(), size);
    }
}

fn element(rng: &mut Rng) -> (u32, u32) {
    let size = rng.within(LANE_SIZES);
    let lane = rng.below_u32(LANE_BYTES >> size);
    ((lane << (size + 1)) | (1 << size), size)
}

fn lanes_three_same(rng: &mut Rng) -> Vec<u32> {
    let (unsigned, opcode, allowed) = rng.pick(&THREE_SAME);
    let (quad, size) = lane_shape(rng, allowed, opcode);
    let r = Regs::new(vector(rng), vector(rng), vector(rng));
    vec![simd_three_same((quad, unsigned, size), opcode, r)]
}

fn lanes_two_register(rng: &mut Rng) -> Vec<u32> {
    let (unsigned, opcode, allowed) = rng.pick(&TWO_REGISTER);
    let (quad, size) = lane_shape(rng, allowed, opcode);
    vec![simd_two_register((quad, unsigned, size), opcode, Regs::two(vector(rng), vector(rng)))]
}

fn lanes_across(rng: &mut Rng) -> Vec<u32> {
    let (unsigned, opcode) = rng.pick(&ACROSS);
    let size = rng.within(ACROSS_SIZES);
    let quad = size == ACROSS_SIZES.high || rng.flip();
    vec![simd_across((quad, unsigned, size), opcode, Regs::two(vector(rng), vector(rng)))]
}

fn lanes_copy(rng: &mut Rng) -> Vec<u32> {
    let (imm5, size) = element(rng);
    let wide = size == LANE_SIZES.high;
    match rng.weighted(&COPY_FORMS) {
        Copy::Duplicate => {
            vec![simd_duplicate(wide || rng.flip(), imm5, Regs::two(vector(rng), source(rng)))]
        }
        Copy::MoveToGeneral => vec![simd_move_to_general(wide, imm5, Regs::two(scratch(rng), vector(rng)))],
        Copy::Insert => vec![simd_insert_general(imm5, Regs::two(vector(rng), source(rng)))],
    }
}

fn lanes_immediate(rng: &mut Rng) -> Vec<u32> {
    let cmode = rng.within(MODIFIED_CMODES);
    let op = u32::from(rng.flip());
    let quad = rng.flip() || op == 1 && cmode == MODIFIED_CMODES.high;
    vec![simd_modified_immediate(quad, op, cmode, rng.within(IMM8), vector(rng))]
}

fn lanes_permute(rng: &mut Rng) -> Vec<u32> {
    let r = Regs::new(vector(rng), vector(rng), vector(rng));
    let size = rng.within(LANE_SIZES);
    vec![simd_permute(size == LANE_SIZES.high || rng.flip(), size, rng.pick(&PERMUTE_OPCODES), r)]
}

fn lanes_shift(rng: &mut Rng) -> Vec<u32> {
    let (unsigned, opcode) = rng.pick(&SHIFT_OPCODES);
    let size = rng.within(LANE_SIZES);
    let width = size + LANE_SHIFT_BASE;
    let immediate = (1 << width) | rng.below_u32(1 << width);
    let quad = size == LANE_SIZES.high || rng.flip();
    let r = Regs::two(vector(rng), vector(rng));
    vec![simd_shift_immediate((quad, unsigned), immediate, opcode, r)]
}

fn aes(rng: &mut Rng) -> Vec<u32> {
    let r = Regs::two(rng.within(ANY_VECTOR), rng.within(ANY_VECTOR));
    vec![crypto_aes(rng.within(AES_OPCODES), r)]
}

fn sha3(rng: &mut Rng) -> Vec<u32> {
    let r = Regs::new(vector(rng), vector(rng), vector(rng));
    match rng.weighted(&SHA3_FORMS) {
        Sha3::Eor3 => vec![sha3_three_register(false, r, vector(rng))],
        Sha3::Bcax => vec![sha3_three_register(true, r, vector(rng))],
        Sha3::Rax1 => vec![sha3_rax1(r)],
        Sha3::Xar => vec![sha3_rotate_xor(rng.within(XAR_ROTATES), r)],
    }
}
