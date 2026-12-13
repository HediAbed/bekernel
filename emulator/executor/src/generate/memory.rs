use crate::encode::Regs;
use crate::encode::memory::{
    MODE_POST, MODE_PRE, MODE_UNSCALED, NO_POST_REGISTER, PAIR_OFFSET_KIND, PAIR_POST, PAIR_PRE,
    atomic_memory, exclusive, load_literal, load_store_indexed, load_store_pair, load_store_register,
    load_store_unsigned, structure_multiple,
};
use crate::encode::system::{data_cache_clean, data_cache_zero, instruction_cache_invalidate};
use crate::generate::integer::Generator;
use crate::generate::registers::{atomic_pointer, index, pointer, scratch, source, vector};
use crate::layout::PAGE_BYTES;
use crate::rng::{Rng, Span};

#[expect(clippy::cast_possible_truncation, reason = "a page is 4096 bytes")]
const PAGE_BYTES_32: u32 = PAGE_BYTES as u32;
const SIZES: Span = Span::new(0, 3);
const WORD_SIZES: Span = Span::new(2, 3);
const SMALL_SCALED: Span = Span::new(0, 12);
const UNSCALED: Span = Span::new(0, 255);
const UNSCALED_SIGNED_BASE: i64 = 128;
const POST_PRE_BYTES: Span = Span::new(0, 64);
const POST_PRE_BYTES_HALF: u32 = 32;
const PAIR_SCALED: Span = Span::new(0, 12);
const PAIR_BASE: i64 = 4;
const PAGE_END_ONE_IN: u64 = 5;
const SIGN_EXTENDING_ONE_IN: u64 = 5;
const REGISTER_OFFSETS: [(u32, bool); 6] =
    [(2, false), (2, true), (3, false), (3, true), (6, true), (7, false)];
const STORE: u32 = 0;
const LOAD: u32 = 1;
const SIGNED_LOAD_TO_X: u32 = 2;
const SIGNED_LOAD_TO_W: u32 = 3;
const QUAD_STORE: u32 = 2;
const QUAD_LOAD: u32 = 3;
const QUAD_SIZE: u32 = 0;
const VECTOR_PAIR_WIDTHS: Span = Span::new(0, 2);
const GENERAL_PAIR_OPCODES: [u32; 2] = [0, 2];
const PAIR_SIGNED_WORD: u32 = 1;
const LITERAL_OPCODES: [u32; 3] = [0, 1, 2];
const LITERAL_WORDS: Span = Span::new(1, 40);
const STRUCTURE_SHAPES: [(u32, bool); 7] = [
    (0b0111, true),
    (0b1010, true),
    (0b0110, true),
    (0b0010, true),
    (0b1000, false),
    (0b0100, false),
    (0b0000, false),
];
const QUAD_SCALE: u32 = 4;

#[derive(Clone, Copy, Debug)]
enum VectorForm {
    Scaled,
    Indexed,
    Register,
}

#[derive(Clone, Copy, Debug)]
enum Post {
    None,
    Immediate,
    Register,
}

#[derive(Clone, Copy, Debug)]
enum Maintenance {
    InstructionInvalidate,
    DataClean,
    DataZero,
}

const VECTOR_FORMS: [(VectorForm, u32); 3] =
    [(VectorForm::Scaled, 1), (VectorForm::Indexed, 1), (VectorForm::Register, 1)];
const POST_FORMS: [(Post, u32); 3] = [(Post::None, 1), (Post::Immediate, 1), (Post::Register, 1)];
const MAINTENANCE: [(Maintenance, u32); 3] =
    [(Maintenance::InstructionInvalidate, 1), (Maintenance::DataClean, 1), (Maintenance::DataZero, 1)];
const STRUCTURE_SIZES: Span = Span::new(0, 3);
const ATOMIC_OPERATIONS: Span = Span::new(0, 7);
const POST_INDEX_REGISTER_ONE_IN: u64 = 3;
const NO_SECOND_REGISTER: u32 = 31;
const MAX_SCALED_IMMEDIATE: u32 = 4095;

pub const FAMILIES: [(Generator, u32); 15] = [
    (unsigned_offset, 8),
    (indexed, 6),
    (register_offset, 4),
    (general_pair, 6),
    (vector_access, 5),
    (vector_pair, 3),
    (structure, 2),
    (exclusive_sequence, 3),
    (exclusive_pair, 1),
    (atomic_operation, 3),
    (compare_and_swap, 2),
    (acquire_release, 2),
    (literal, 1),
    (maintenance, 1),
    (store_pair_with_writeback, 2),
];

fn scaled_offset(rng: &mut Rng, size: u32) -> u32 {
    if rng.chance(PAGE_END_ONE_IN) {
        let bytes = 1_u32 << size;
        MAX_SCALED_IMMEDIATE - rng.within(SMALL_SCALED) % (PAGE_BYTES_32 / bytes).max(1)
    } else {
        rng.within(SMALL_SCALED)
    }
}

fn general_opcode(rng: &mut Rng, size: u32) -> u32 {
    if rng.flip() {
        return STORE;
    }
    let sign_extends = size < WORD_SIZES.high && !rng.chance(SIGN_EXTENDING_ONE_IN);
    if !sign_extends {
        return LOAD;
    }
    if size == WORD_SIZES.low && rng.flip() {
        SIGNED_LOAD_TO_X
    } else if size < WORD_SIZES.low {
        if rng.flip() { SIGNED_LOAD_TO_X } else { SIGNED_LOAD_TO_W }
    } else {
        LOAD
    }
}

fn unsigned_offset(rng: &mut Rng) -> Vec<u32> {
    let size = rng.within(SIZES);
    let opcode = general_opcode(rng, size);
    let offset = scaled_offset(rng, size);
    vec![load_store_unsigned(size, false, opcode, offset, (pointer(rng), source(rng)))]
}

fn distinct(rng: &mut Rng, base: u32) -> u32 {
    loop {
        let register = scratch(rng);
        if register != base {
            return register;
        }
    }
}

fn indexed(rng: &mut Rng) -> Vec<u32> {
    let size = rng.within(SIZES);
    let opcode = general_opcode(rng, size);
    let base = pointer(rng);
    let kind = rng.pick(&[MODE_UNSCALED, MODE_POST, MODE_PRE]);
    let offset = if kind == MODE_UNSCALED {
        i64::from(rng.within(UNSCALED)) - UNSCALED_SIGNED_BASE
    } else {
        i64::from(rng.within(POST_PRE_BYTES)) - i64::from(POST_PRE_BYTES_HALF)
    };
    let transfer = if kind == MODE_UNSCALED { source(rng) } else { distinct(rng, base) };
    vec![load_store_indexed(size, false, opcode, (kind, offset), (base, transfer))]
}

fn register_offset(rng: &mut Rng) -> Vec<u32> {
    let size = rng.within(SIZES);
    let opcode = general_opcode(rng, size);
    let extend = rng.pick(&REGISTER_OFFSETS);
    let r = Regs::new(source(rng), pointer(rng), index(rng));
    vec![load_store_register(size, false, opcode, extend, r)]
}

fn pair_offset(rng: &mut Rng) -> i64 {
    i64::from(rng.within(PAIR_SCALED)) - PAIR_BASE
}

fn general_pair(rng: &mut Rng) -> Vec<u32> {
    let base = pointer(rng);
    let kind = rng.pick(&[PAIR_OFFSET_KIND, PAIR_POST, PAIR_PRE]);
    let load = rng.flip();
    let opcode = if load && rng.chance(SIGN_EXTENDING_ONE_IN * SIGN_EXTENDING_ONE_IN) {
        PAIR_SIGNED_WORD
    } else {
        rng.pick(&GENERAL_PAIR_OPCODES)
    };
    let first = distinct(rng, base);
    let mut second = distinct(rng, base);
    while second == first {
        second = distinct(rng, base);
    }
    vec![load_store_pair(opcode, false, kind, load, pair_offset(rng), (first, second, base))]
}

fn store_pair_with_writeback(rng: &mut Rng) -> Vec<u32> {
    let base = pointer(rng);
    let first = distinct(rng, base);
    let second = distinct(rng, first);
    let push = load_store_pair(
        GENERAL_PAIR_OPCODES[1],
        false,
        PAIR_PRE,
        false,
        -i64::from(PAIR_SCALED.high),
        (first, second, base),
    );
    let pop = load_store_pair(
        GENERAL_PAIR_OPCODES[1],
        false,
        PAIR_POST,
        true,
        i64::from(PAIR_SCALED.high),
        (first, second, base),
    );
    vec![push, pop]
}

fn vector_access(rng: &mut Rng) -> Vec<u32> {
    let wide = rng.flip();
    let (size, opcode) = if wide {
        (QUAD_SIZE, if rng.flip() { QUAD_LOAD } else { QUAD_STORE })
    } else {
        (rng.within(SIZES), if rng.flip() { LOAD } else { STORE })
    };
    let register = vector(rng);
    let base = pointer(rng);
    match rng.weighted(&VECTOR_FORMS) {
        VectorForm::Scaled => vec![load_store_unsigned(
            size,
            true,
            opcode,
            scaled_offset(rng, size.max(if wide { QUAD_SCALE } else { 0 })),
            (base, register),
        )],
        VectorForm::Indexed => {
            let kind = rng.pick(&[MODE_UNSCALED, MODE_POST, MODE_PRE]);
            let offset = i64::from(rng.within(POST_PRE_BYTES)) - i64::from(POST_PRE_BYTES_HALF);
            vec![load_store_indexed(size, true, opcode, (kind, offset), (base, register))]
        }
        VectorForm::Register => {
            let extend = rng.pick(&REGISTER_OFFSETS);
            vec![load_store_register(size, true, opcode, extend, Regs::new(register, base, index(rng)))]
        }
    }
}

fn vector_pair(rng: &mut Rng) -> Vec<u32> {
    let base = pointer(rng);
    let kind = rng.pick(&[PAIR_OFFSET_KIND, PAIR_POST, PAIR_PRE]);
    let first = vector(rng);
    let second = vector(rng);
    vec![load_store_pair(
        rng.within(VECTOR_PAIR_WIDTHS),
        true,
        kind,
        rng.flip(),
        pair_offset(rng),
        (first, second, base),
    )]
}

fn structure(rng: &mut Rng) -> Vec<u32> {
    let shape = rng.pick(&STRUCTURE_SHAPES);
    let (shape_code, _) = shape;
    let quad = rng.flip();
    let size = if shape.1 {
        rng.within(STRUCTURE_SIZES)
    } else {
        rng.within(Span::new(0, STRUCTURE_SIZES.high - 1))
    };
    let post = match rng.weighted(&POST_FORMS) {
        Post::None => None,
        Post::Immediate => Some(NO_POST_REGISTER),
        Post::Register => Some(index(rng)),
    };
    let r = Regs::two(vector(rng), pointer(rng));
    vec![structure_multiple(quad, rng.flip(), (shape_code, size), post, r)]
}

fn exclusive_sequence(rng: &mut Rng) -> Vec<u32> {
    let size = rng.within(SIZES);
    let base = atomic_pointer(rng);
    let (data, status) = (distinct(rng, base), distinct(rng, base));
    let acquire = rng.flip();
    let release = rng.flip();
    let load =
        exclusive(size, (false, true, false, acquire), (NO_SECOND_REGISTER, NO_SECOND_REGISTER, base, data));
    let store = exclusive(size, (false, false, false, release), (status, NO_SECOND_REGISTER, base, data));
    if rng.chance(SIGN_EXTENDING_ONE_IN * SIGN_EXTENDING_ONE_IN) { vec![store] } else { vec![load, store] }
}

fn exclusive_pair(rng: &mut Rng) -> Vec<u32> {
    let size = rng.within(WORD_SIZES);
    let base = atomic_pointer(rng);
    let (first, second, status) = (distinct(rng, base), distinct(rng, base), distinct(rng, base));
    let load = exclusive(size, (false, true, true, rng.flip()), (NO_SECOND_REGISTER, second, base, first));
    let store = exclusive(size, (false, false, true, rng.flip()), (status, second, base, first));
    vec![load, store]
}

fn atomic_operation(rng: &mut Rng) -> Vec<u32> {
    let size = rng.within(SIZES);
    let swap = rng.chance(POST_INDEX_REGISTER_ONE_IN);
    let operation = if swap { (1, 0) } else { (0, rng.within(ATOMIC_OPERATIONS)) };
    let order = (rng.flip(), rng.flip());
    vec![atomic_memory(size, order, operation, (source(rng), atomic_pointer(rng), source(rng)))]
}

fn compare_and_swap(rng: &mut Rng) -> Vec<u32> {
    let size = rng.within(SIZES);
    let flags = (true, rng.flip(), true, rng.flip());
    vec![exclusive(size, flags, (scratch(rng), NO_SECOND_REGISTER, atomic_pointer(rng), scratch(rng)))]
}

fn acquire_release(rng: &mut Rng) -> Vec<u32> {
    let size = rng.within(SIZES);
    let load = rng.flip();
    vec![exclusive(
        size,
        (true, load, false, true),
        (NO_SECOND_REGISTER, NO_SECOND_REGISTER, atomic_pointer(rng), source(rng)),
    )]
}

fn literal(rng: &mut Rng) -> Vec<u32> {
    let words = i64::from(rng.within(LITERAL_WORDS));
    vec![load_literal(rng.pick(&LITERAL_OPCODES), false, words, scratch(rng))]
}

fn maintenance(rng: &mut Rng) -> Vec<u32> {
    let base = pointer(rng);
    match rng.weighted(&MAINTENANCE) {
        Maintenance::InstructionInvalidate => vec![instruction_cache_invalidate(base)],
        Maintenance::DataClean => vec![data_cache_clean(base)],
        Maintenance::DataZero => vec![data_cache_zero(base)],
    }
}
