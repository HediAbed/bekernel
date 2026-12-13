use crate::encode::Regs;
use crate::encode::branch::{KIND_BLR, KIND_BR, KIND_RET, branch_register, breakpoint};
use crate::encode::integer::{Arith, add_sub_imm, move_wide};
use crate::encode::memory::{PAIR_POST, PAIR_PRE, load_store_pair, load_store_unsigned};
use crate::generate::chunk::{Chunk, Label, Relocation};
use crate::generate::registers::{COUNTER, FRAME_BASE, SECOND_TARGET, TARGET, source};
use crate::generate::{integer, memory, system, vector};
use crate::rng::{Rng, Span};

type Generator = integer::Generator;

const MAIN_CHUNKS: Span = Span::new(3, 9);
const FUNCTIONS: Span = Span::new(1, 3);
const BODY_WORDS: Span = Span::new(2, 14);
const FUNCTION_WORDS: Span = Span::new(1, 6);
const LOOP_ITERATIONS: Span = Span::new(2, 9);
const CONDITIONS: Span = Span::new(0, 14);
const NOT_EQUAL: u32 = 1;
const TEST_BITS: Span = Span::new(0, 63);
const SELF_MODIFY_REGISTER: u32 = 15;
const SELF_MODIFY_SHIFT: u32 = 16;
const STORE_OPCODE: u32 = 0;
const WORD_SIZE: u32 = 2;
const FRAME_WORDS: i64 = 4;
const EXIT_CODE: u32 = 0xdead;
const FRAME_POINTER: u32 = 29;
const LINK_REGISTER: u32 = 30;
const HALF_MASK: u32 = 0xffff;
const MOVE_ZERO: u32 = 2;
const MOVE_KEEP: u32 = 3;
const UPPER_HALF: u32 = 1;
const SELF_MODIFY_REPLACEMENTS: [(bool, u32, u32); 3] = [(false, 3, 1), (true, 1, 2), (false, 7, 3)];
const PAIR_OPCODE_64: u32 = 2;

#[derive(Clone, Copy, Debug)]
enum Ending {
    Fall,
    Jump,
    Conditional,
    CompareBranch,
    TestBranch,
    Call,
    CallIndirect,
    JumpIndirect,
    ReturnIndirect,
    CountedLoop,
    CompareLoop,
    SelfModify,
}

const ENDINGS: [(Ending, u32); 12] = [
    (Ending::Fall, 3),
    (Ending::Jump, 2),
    (Ending::Conditional, 5),
    (Ending::CompareBranch, 2),
    (Ending::TestBranch, 2),
    (Ending::Call, 3),
    (Ending::CallIndirect, 1),
    (Ending::JumpIndirect, 1),
    (Ending::ReturnIndirect, 1),
    (Ending::CountedLoop, 4),
    (Ending::CompareLoop, 2),
    (Ending::SelfModify, 1),
];

#[derive(Clone, Copy, Debug)]
enum Category {
    Integer,
    Memory,
    Vector,
    System,
}

const CATEGORY_COUNT: usize = 4;

type Categories = [(Category, u32); CATEGORY_COUNT];

const CATEGORIES: Categories =
    [(Category::Integer, 50), (Category::Memory, 28), (Category::Vector, 14), (Category::System, 4)];
const CATEGORIES_WITHOUT_TABLE: Categories =
    [(Category::Integer, 62), (Category::Memory, 33), (Category::Vector, 4), (Category::System, 1)];

fn family(rng: &mut Rng, table: &[(Generator, u32)]) -> Vec<u32> {
    let generator = rng.weighted(table);
    generator(rng)
}

fn instruction(rng: &mut Rng, categories: &Categories) -> Vec<u32> {
    match rng.weighted(categories) {
        Category::Integer => family(rng, &integer::FAMILIES),
        Category::Memory => family(rng, &memory::FAMILIES),
        Category::Vector => family(rng, &vector::FAMILIES),
        Category::System => family(rng, &system::FAMILIES),
    }
}

fn body(rng: &mut Rng, categories: &Categories, words: Span) -> Vec<u32> {
    let wanted = rng.within(words) as usize;
    let mut out = Vec::new();
    while out.len() < wanted {
        out.extend(instruction(rng, categories));
    }
    out
}

fn any_main(rng: &mut Rng, count: usize) -> Label {
    Label::start(rng.index(count + 1))
}

fn function_label(rng: &mut Rng, first: usize, functions: usize) -> Label {
    Label::start(first + rng.index(functions))
}

fn address_of(chunk: &mut Chunk, register: u32, label: Label) {
    chunk.link(Relocation::Address { rd: register }, label);
}

fn replacement_word(rng: &mut Rng) -> u32 {
    let (subtract, immediate, register) = rng.pick(&SELF_MODIFY_REPLACEMENTS);
    add_sub_imm(Arith { wide: true, subtract, flags: false }, false, immediate, Regs::two(register, register))
}

fn self_modify(rng: &mut Rng, chunk: &mut Chunk, target: Label) {
    let word = replacement_word(rng);
    address_of(chunk, TARGET, target);
    chunk.words([
        move_wide(false, MOVE_ZERO, 0, word & HALF_MASK, SELF_MODIFY_REGISTER),
        move_wide(false, MOVE_KEEP, UPPER_HALF, word >> SELF_MODIFY_SHIFT, SELF_MODIFY_REGISTER),
        load_store_unsigned(WORD_SIZE, false, STORE_OPCODE, 0, (TARGET, SELF_MODIFY_REGISTER)),
    ]);
    if rng.flip() {
        chunk.words([crate::encode::system::instruction_cache_invalidate(TARGET)]);
    }
}

fn counted_loop(rng: &mut Rng, chunk: &mut Chunk, plan: &Shape, (index, compare): (usize, bool)) {
    chunk.words([move_wide(true, MOVE_ZERO, 0, rng.within(LOOP_ITERATIONS), COUNTER)]);
    let head = chunk.pieces.len();
    chunk.words(body(rng, plan.categories, FUNCTION_WORDS));
    chunk.words([add_sub_imm(
        Arith { wide: true, subtract: true, flags: !compare },
        false,
        1,
        Regs::two(COUNTER, COUNTER),
    )]);
    let label = Label { chunk: index, word: head };
    if compare {
        chunk.link(Relocation::CompareBranch { width64: true, nonzero: true, rt: COUNTER }, label);
    } else {
        chunk.link(Relocation::Condition(NOT_EQUAL), label);
    }
}

fn ending(rng: &mut Rng, chunk: &mut Chunk, plan: &Shape, index: usize) {
    match rng.weighted(&ENDINGS) {
        Ending::Fall => {}
        Ending::Jump => chunk.link(Relocation::Branch { link: false }, any_main(rng, plan.mains)),
        Ending::Conditional => {
            chunk.link(Relocation::Condition(rng.within(CONDITIONS)), any_main(rng, plan.mains));
        }
        Ending::CompareBranch => chunk.link(
            Relocation::CompareBranch { width64: rng.flip(), nonzero: rng.flip(), rt: source(rng) },
            any_main(rng, plan.mains),
        ),
        Ending::TestBranch => chunk.link(
            Relocation::TestBranch { nonzero: rng.flip(), bit: rng.within(TEST_BITS), rt: source(rng) },
            any_main(rng, plan.mains),
        ),
        Ending::Call => {
            chunk.link(
                Relocation::Branch { link: true },
                function_label(rng, plan.first_function, plan.functions),
            );
        }
        Ending::CallIndirect => {
            address_of(chunk, TARGET, function_label(rng, plan.first_function, plan.functions));
            chunk.words([branch_register(KIND_BLR, TARGET)]);
        }
        Ending::JumpIndirect => {
            address_of(chunk, TARGET, any_main(rng, plan.mains));
            chunk.words([branch_register(KIND_BR, TARGET)]);
        }
        Ending::ReturnIndirect => {
            address_of(chunk, SECOND_TARGET, any_main(rng, plan.mains));
            chunk.words([branch_register(KIND_RET, SECOND_TARGET)]);
        }
        Ending::CountedLoop => {
            counted_loop(rng, chunk, plan, (index, false));
        }
        Ending::CompareLoop => {
            counted_loop(rng, chunk, plan, (index, true));
        }
        Ending::SelfModify => {
            let later = (index + 1 + rng.index(plan.mains + 1 - index.min(plan.mains))).min(plan.mains);
            self_modify(rng, chunk, Label::start(later));
        }
    }
}

struct Shape {
    mains: usize,
    first_function: usize,
    functions: usize,
    categories: &'static Categories,
}

fn main_chunk(rng: &mut Rng, plan: &Shape, index: usize) -> Chunk {
    let mut chunk = Chunk::default();
    chunk.words(body(rng, plan.categories, BODY_WORDS));
    ending(rng, &mut chunk, plan, index);
    chunk
}

fn exit_chunk() -> Chunk {
    let mut chunk = Chunk::default();
    chunk.words([breakpoint(EXIT_CODE)]);
    chunk
}

fn function_chunk(rng: &mut Rng, plan: &Shape, index: usize) -> Chunk {
    let mut chunk = Chunk::default();
    let calls = index + 1 < plan.first_function + plan.functions && rng.flip();
    if calls {
        chunk.words([load_store_pair(
            PAIR_OPCODE_64,
            false,
            PAIR_PRE,
            false,
            -FRAME_WORDS,
            (FRAME_POINTER, LINK_REGISTER, FRAME_BASE),
        )]);
    }
    chunk.words(body(rng, plan.categories, FUNCTION_WORDS));
    if calls {
        chunk.link(Relocation::Branch { link: true }, Label::start(index + 1));
        chunk.words([load_store_pair(
            PAIR_OPCODE_64,
            false,
            PAIR_POST,
            true,
            FRAME_WORDS,
            (FRAME_POINTER, LINK_REGISTER, FRAME_BASE),
        )]);
    }
    chunk.words([branch_register(KIND_RET, LINK_REGISTER)]);
    chunk
}

#[must_use]
pub fn chunks(rng: &mut Rng, table: bool) -> Vec<Chunk> {
    let mains = rng.within(MAIN_CHUNKS) as usize;
    let functions = rng.within(FUNCTIONS) as usize;
    let categories = if table { &CATEGORIES } else { &CATEGORIES_WITHOUT_TABLE };
    let plan = Shape { mains, first_function: mains + 1, functions, categories };
    let mut out: Vec<Chunk> = (0..mains).map(|index| main_chunk(rng, &plan, index)).collect();
    out.push(exit_chunk());
    for index in plan.first_function..plan.first_function + functions {
        out.push(function_chunk(rng, &plan, index));
    }
    out.push(exit_chunk());
    out
}
