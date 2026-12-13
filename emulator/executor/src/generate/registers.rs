use kwemu_state::{Registers, Vector};

use crate::rng::{Rng, Span};
use crate::space::{CANONICAL_LIMIT, CODE_BASE, DATA_PAGES, IRQ_VA, PAGE_SIZE, data_page};

pub const INDEX: Span = Span::new(8, 11);
pub const SAFE_POINTERS: Span = Span::new(19, 21);
pub const ATOMIC_POINTER: u32 = 22;
pub const FRAME_BASE: u32 = 23;
pub const HOSTILE_POINTERS: Span = Span::new(24, 25);
pub const HOSTILE_ATOMIC_POINTER: u32 = 26;
const SCRATCH_LOW: Span = Span::new(0, 7);
const SCRATCH_HIGH: Span = Span::new(12, 15);
const SCRATCH_CHOICES: Span = Span::new(0, 11);
pub const TARGET: u32 = 16;
pub const SECOND_TARGET: u32 = 17;
pub const IRQ_POINTER: u32 = 27;
pub const COUNTER: u32 = 28;
pub const ZERO: u32 = 31;
pub const STACK: u32 = 31;
pub const VECTORS: Span = Span::new(0, 15);
pub const ANY_VECTOR: Span = Span::new(0, 31);

const ZERO_REGISTER_ONE_IN: u64 = 12;
const STACK_ONE_IN: u64 = 5;
const WILD_INDEX_ONE_IN: u64 = 8;
const HOSTILE_USE_ONE_IN: u64 = 4;
const SAFE_BASE: u64 = 512;
const SAFE_SPREAD: u64 = PAGE_SIZE - 2 * SAFE_BASE;
const SMALL_INDEX: Span = Span::new(0, 64);
const COUNTER_START: Span = Span::new(2, 9);
const STRADDLE_BACK: Span = Span::new(0, 16);
const FLAG_NIBBLE_MASK: u32 = 0xf;
const FLAG_SHIFT: u32 = 28;
const ALIGN_PAGE_MASK: u64 = PAGE_SIZE - 1;
const DOUBLE_ALIGN_MASK: u64 = !0x7;
const QUAD_ALIGN_MASK: u64 = !0xf;
const MID_PAGE: u64 = PAGE_SIZE / 2;
const MID_SPREAD: u64 = PAGE_SIZE / 4;
const WRAP_BASE: u64 = u64::MAX - 0x1f;
const WRAP_SPREAD: u64 = 0x20;
const LIMIT_BACK: u64 = 0x20;
const CODE_WINDOW: u64 = PAGE_SIZE * 2;
const SAFE_PAGES: [usize; 3] = [0, 2, 3];
const STACK_PAGE: usize = 1;
const FRAME_OFFSET: u64 = 3584;
const FRAME_SPREAD: u64 = 256;
const WRITABLE_PAGES: usize = 4;
const FP_RMODE_SHIFT: u32 = 22;
const FP_RMODES: [u32; 4] = [0, 1, 2, 3];
const FP_FLAGS: [u32; 4] = [0, 1 << 24, 1 << 25, (1 << 24) | (1 << 25)];

const DOUBLE_EDGES: [u64; 14] = [
    0,
    0x8000_0000_0000_0000,
    0x3ff0_0000_0000_0000,
    0xbff0_0000_0000_0000,
    0x4000_0000_0000_0000,
    0x7ff0_0000_0000_0000,
    0xfff0_0000_0000_0000,
    0x7ff8_0000_0000_0000,
    0x7ff0_0000_0000_0001,
    0x0000_0000_0000_0001,
    0x000f_ffff_ffff_ffff,
    0x7fef_ffff_ffff_ffff,
    0x43e0_0000_0000_0000,
    0xc3e0_0000_0000_0000,
];
const SINGLE_EDGES: [u32; 12] = [
    0,
    0x8000_0000,
    0x3f80_0000,
    0xbf80_0000,
    0x7f80_0000,
    0xff80_0000,
    0x7fc0_0000,
    0x7f80_0001,
    0x0000_0001,
    0x007f_ffff,
    0x7f7f_ffff,
    0x4f00_0000,
];
const INTEGER_EDGES: [u64; 12] = [
    0,
    1,
    2,
    0x7fff_ffff,
    0x8000_0000,
    0xffff_ffff,
    0x1_0000_0000,
    0x7fff_ffff_ffff_ffff,
    0x8000_0000_0000_0000,
    u64::MAX,
    0xffff_ffff_8000_0000,
    0x8000_0000_ffff_ffff,
];

#[derive(Clone, Copy, Debug)]
enum Value {
    Small,
    Random,
    Narrow,
    Negative,
    Edge,
}

#[derive(Clone, Copy, Debug)]
enum Lane {
    Random,
    Double,
    SinglePair,
    Integer,
}

#[derive(Clone, Copy, Debug)]
enum Target {
    Aligned,
    PageEnd,
    Quad,
    Anywhere,
    Wrap,
    Limit,
    CodeWindow,
    PageStart,
}

const VALUE_KINDS: [(Value, u32); 5] =
    [(Value::Small, 2), (Value::Random, 1), (Value::Narrow, 1), (Value::Negative, 1), (Value::Edge, 3)];
const LANE_KINDS: [(Lane, u32); 4] =
    [(Lane::Random, 1), (Lane::Double, 1), (Lane::SinglePair, 1), (Lane::Integer, 1)];
const TARGET_KINDS: [(Target, u32); 8] = [
    (Target::Aligned, 4),
    (Target::PageEnd, 4),
    (Target::Quad, 1),
    (Target::Anywhere, 1),
    (Target::Wrap, 1),
    (Target::Limit, 1),
    (Target::CodeWindow, 1),
    (Target::PageStart, 1),
];
const SMALL_VALUE: Span = Span::new(0, 15);
const NARROW_MASK: u64 = 0xffff_ffff;
const HALF_SHIFT: u32 = 32;

fn integer(rng: &mut Rng) -> u64 {
    match rng.weighted(&VALUE_KINDS) {
        Value::Small => u64::from(rng.within(SMALL_VALUE)),
        Value::Random => rng.next_u64(),
        Value::Narrow => rng.next_u64() & NARROW_MASK,
        Value::Negative => 0_u64.wrapping_sub(u64::from(rng.within(SMALL_VALUE))),
        Value::Edge => rng.pick(&INTEGER_EDGES),
    }
}

fn lane(rng: &mut Rng) -> u64 {
    match rng.weighted(&LANE_KINDS) {
        Lane::Random => rng.next_u64(),
        Lane::Double => rng.pick(&DOUBLE_EDGES),
        Lane::SinglePair => {
            (u64::from(rng.pick(&SINGLE_EDGES)) << HALF_SHIFT) | u64::from(rng.pick(&SINGLE_EDGES))
        }
        Lane::Integer => integer(rng),
    }
}

fn pointer_target(rng: &mut Rng) -> u64 {
    let in_page = rng.below(PAGE_SIZE);
    match rng.weighted(&TARGET_KINDS) {
        Target::Aligned => {
            (data_page(rng.index(WRITABLE_PAGES)) + MID_PAGE + rng.below(MID_SPREAD)) & DOUBLE_ALIGN_MASK
        }
        Target::PageEnd => {
            data_page(rng.index(WRITABLE_PAGES)) + PAGE_SIZE - u64::from(rng.within(STRADDLE_BACK))
        }
        Target::Quad => data_page(rng.index(DATA_PAGES)) + (in_page & QUAD_ALIGN_MASK),
        Target::Anywhere => data_page(rng.index(DATA_PAGES)) + in_page,
        Target::Wrap => WRAP_BASE + rng.below(WRAP_SPREAD),
        Target::Limit => CANONICAL_LIMIT - u64::from(rng.within(STRADDLE_BACK)) - LIMIT_BACK,
        Target::CodeWindow => CODE_BASE + (rng.below(CODE_WINDOW) & DOUBLE_ALIGN_MASK),
        Target::PageStart => data_page(rng.index(DATA_PAGES)) & !ALIGN_PAGE_MASK,
    }
}

fn safe_target(rng: &mut Rng) -> u64 {
    (data_page(rng.pick(&SAFE_PAGES)) + SAFE_BASE + rng.below(SAFE_SPREAD)) & QUAD_ALIGN_MASK
}

#[must_use]
pub fn initial(rng: &mut Rng, hostile: bool) -> Registers {
    let mut regs = Registers::ZERO;
    for register in &mut regs.x {
        *register = integer(rng);
    }
    for index in INDEX.low..=INDEX.high {
        let wild = hostile && rng.chance(WILD_INDEX_ONE_IN);
        regs.x[index as usize] = if wild { integer(rng) } else { u64::from(rng.within(SMALL_INDEX)) };
    }
    for index in SAFE_POINTERS.low..=SAFE_POINTERS.high {
        regs.x[index as usize] = safe_target(rng);
    }
    regs.x[ATOMIC_POINTER as usize] = safe_target(rng);
    regs.x[FRAME_BASE as usize] =
        data_page(STACK_PAGE) + FRAME_OFFSET + (rng.below(FRAME_SPREAD) & QUAD_ALIGN_MASK);
    for index in HOSTILE_POINTERS.low..=HOSTILE_ATOMIC_POINTER {
        regs.x[index as usize] = if hostile { pointer_target(rng) } else { safe_target(rng) };
    }
    regs.x[IRQ_POINTER as usize] = IRQ_VA;
    regs.x[COUNTER as usize] = u64::from(rng.within(COUNTER_START));
    regs.sp = (data_page(STACK_PAGE) + MID_PAGE + rng.below(MID_SPREAD)) & QUAD_ALIGN_MASK;
    regs.pc = CODE_BASE;
    regs.nzcv = (rng.below_u32(FLAG_NIBBLE_MASK + 1)) << FLAG_SHIFT;
    regs.fpcr = (rng.pick(&FP_RMODES) << FP_RMODE_SHIFT) | rng.pick(&FP_FLAGS);
    regs.tpidr_el0 = rng.next_u64();
    for vector in &mut regs.v {
        *vector = Vector::new(lane(rng), lane(rng));
    }
    regs
}

#[must_use]
pub fn scratch(rng: &mut Rng) -> u32 {
    let choice = rng.within(SCRATCH_CHOICES);
    if choice <= SCRATCH_LOW.high { choice } else { choice - SCRATCH_LOW.high - 1 + SCRATCH_HIGH.low }
}

#[must_use]
pub fn source(rng: &mut Rng) -> u32 {
    if rng.chance(ZERO_REGISTER_ONE_IN) { ZERO } else { scratch(rng) }
}

#[must_use]
pub fn pointer(rng: &mut Rng) -> u32 {
    if rng.chance(STACK_ONE_IN) {
        STACK
    } else if rng.chance(HOSTILE_USE_ONE_IN) {
        rng.within(HOSTILE_POINTERS)
    } else {
        rng.within(SAFE_POINTERS)
    }
}

#[must_use]
pub fn atomic_pointer(rng: &mut Rng) -> u32 {
    if rng.chance(HOSTILE_USE_ONE_IN) { HOSTILE_ATOMIC_POINTER } else { ATOMIC_POINTER }
}

#[must_use]
pub fn index(rng: &mut Rng) -> u32 {
    rng.within(INDEX)
}

#[must_use]
pub fn vector(rng: &mut Rng) -> u32 {
    rng.within(VECTORS)
}
