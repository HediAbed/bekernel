use kwemu_state::Exit;
use kwemu_state::field::{Bit, Field, rd, rm, rn};

use super::arith::{UNSIGNED, WIDE};
use super::halves::{LaneFn, PerLane, map_quad};
use super::lanes::{
    BITS_DOUBLE, BITS_HALF, BITS_WORD, Quad, ZERO, get, half_of, lane_total, put, read, write,
    write_narrowed, write_scalar,
};
use crate::context::Context;
use crate::families::fp::arith::{
    FixedPoint, Rounding, abs, compare_equal, compare_greater, compare_greater_equal, convert, div, fpcr_rounding,
    from_fixed, max, max_num, min, min_num, mul, mul_add, mulx, negate, recip_estimate, recip_exponent,
    recip_step, round_int, rsqrt_estimate, rsqrt_step, sqrt, sub, to_fixed, add,
};
use crate::memory::Memory;
use crate::shared::fpu::{DOUBLE, Format, HALF, SINGLE};

const SCALAR: Bit = Bit::new(28);
const ODD_ROUNDING_SIZE: Bit = Bit::new(22);
const SELECT_SECOND: Bit = Bit::new(23);
const ELEMENT_SIZE: Bit = Bit::new(22);
const ELEMENT_H: Bit = Bit::new(11);
const ELEMENT_L: Bit = Bit::new(21);
const THREE_SAME_OPCODE: Field = Field::new(15, 11);
const MISC_OPCODE: Field = Field::new(16, 12);
const INDEXED_OPCODE: Field = Field::new(15, 12);
const SHIFT_OPCODE: Field = Field::new(15, 11);
const IMMH: Field = Field::new(22, 19);
const IMMHB: Field = Field::new(22, 16);
const ELEMENT_REGISTER: Field = Field::new(20, 16);
const OPCODE_MAXNM: u32 = 0b11000;
const OPCODE_FMLA: u32 = 0b11001;
const OPCODE_ADD: u32 = 0b11010;
const OPCODE_MULX: u32 = 0b11011;
const OPCODE_COMPARE_EQUAL: u32 = 0b11100;
const OPCODE_ABSOLUTE_COMPARE: u32 = 0b11101;
const OPCODE_MAX: u32 = 0b11110;
const OPCODE_STEP: u32 = 0b11111;
const MISC_FRINT_NEAREST: u32 = 0b11000;
const MISC_FRINT_MINUS: u32 = 0b11001;
const MISC_CONVERT_NEAREST: u32 = 0b11010;
const MISC_CONVERT_MINUS: u32 = 0b11011;
const MISC_CONVERT_AWAY: u32 = 0b11100;
const MISC_FIXED_ESTIMATE: u32 = 0b11101;
const MISC_SQRT_EXPONENT: u32 = 0b11111;
const MISC_COMPARE_GREATER: u32 = 0b01100;
const MISC_COMPARE_EQUAL: u32 = 0b01101;
const MISC_COMPARE_LESS: u32 = 0b01110;
const MISC_ABS_NEG: u32 = 0b01111;
const MISC_NARROW: u32 = 0b10110;
const MISC_LONG: u32 = 0b10111;
const ACROSS_MAXNM: u32 = 0b01100;
const PAIRWISE_MAXNM: u32 = 0b01100;
const PAIRWISE_ADD: u32 = 0b01101;
const PAIRWISE_MAX: u32 = 0b01111;
const FIXED_FROM_INTEGER: u32 = 0b11100;
const INDEXED_FMLA: u32 = 0b0001;
const INDEXED_FMLS: u32 = 0b0101;
const INDEXED_FMUL: u32 = 0b1001;
const IMMH_DOUBLE: u32 = 0b1000;
const IMMH_SINGLE: u32 = 0b0100;
const FIXED_BITS_DOUBLE: u32 = 128;
const FIXED_BITS_SINGLE: u32 = 64;
const LANES_WIDE_DOUBLE: u32 = 2;
const LANES_WIDE_SINGLE: u32 = 4;
const LANES_NARROW_SINGLE: u32 = 2;
const HALF_LANE_SHIFT: u32 = 32;
const PAIR_STEP: u32 = 2;
const ACROSS_PAIR_FIRST: u32 = 0;
const ACROSS_PAIR_SECOND: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bin {
    Add,
    Sub,
    Mul,
    Div,
    Mulx,
    AbsDiff,
    Max,
    Min,
    MaxNum,
    MinNum,
    CompareEqual,
    CompareGreaterEqual,
    CompareGreater,
    AbsGreaterEqual,
    AbsGreater,
    ReciprocalStep,
    RsqrtStep,
    MultiplyAdd,
    MultiplySubtract,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Zero {
    Greater,
    GreaterEqual,
    Equal,
    LessEqual,
    Less,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Un {
    Abs,
    Neg,
    Sqrt,
    Round(Rounding, bool),
    ToInteger(Rounding, bool, u32),
    FromInteger(bool, u32),
    ReciprocalEstimate,
    RsqrtEstimate,
    ReciprocalExponent,
    CompareZero(Zero),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Both,
    Vector,
    Scalar,
}

#[derive(Clone, Copy)]
struct ThreeSame {
    op: Bin,
    pair: bool,
    scalar: bool,
}

#[derive(Clone, Copy)]
struct Misc {
    op: Un,
    form: Form,
}

#[derive(Clone, Copy)]
struct Environment {
    format: Format,
    fpcr: u32,
}

#[expect(clippy::inline_always)]
#[inline(always)]
fn bin(env: Environment, op: Bin, (a, b): (u64, u64), accumulator: u64, flags: &mut u32) -> u64 {
    let Environment { format, fpcr } = env;
    let all = format.width_mask();
    match op {
        Bin::Add => add(format, a, b, fpcr, flags),
        Bin::Sub => sub(format, a, b, fpcr, flags),
        Bin::Mul => mul(format, a, b, fpcr, flags),
        Bin::Div => div(format, a, b, fpcr, flags),
        Bin::Mulx => mulx(format, a, b, fpcr, flags),
        Bin::AbsDiff => abs(format, sub(format, a, b, fpcr, flags)),
        Bin::Max => max(format, a, b, fpcr, flags),
        Bin::Min => min(format, a, b, fpcr, flags),
        Bin::MaxNum => max_num(format, a, b, fpcr, flags),
        Bin::MinNum => min_num(format, a, b, fpcr, flags),
        Bin::CompareEqual => select(compare_equal(format, a, b, fpcr, flags), all),
        Bin::CompareGreaterEqual => select(compare_greater_equal(format, a, b, fpcr, flags), all),
        Bin::CompareGreater => select(compare_greater(format, a, b, fpcr, flags), all),
        Bin::AbsGreaterEqual => {
            select(compare_greater_equal(format, abs(format, a), abs(format, b), fpcr, flags), all)
        }
        Bin::AbsGreater => select(compare_greater(format, abs(format, a), abs(format, b), fpcr, flags), all),
        Bin::ReciprocalStep => recip_step(format, a, b, fpcr, flags),
        Bin::RsqrtStep => rsqrt_step(format, a, b, fpcr, flags),
        Bin::MultiplyAdd => mul_add(format, accumulator, a, b, fpcr, flags),
        Bin::MultiplySubtract => mul_add(format, accumulator, negate(format, a), b, fpcr, flags),
    }
}

const fn select(condition: bool, all: u64) -> u64 {
    if condition { all } else { 0 }
}

fn compare_zero(env: Environment, kind: Zero, a: u64, flags: &mut u32) -> u64 {
    let Environment { format, fpcr } = env;
    let held = match kind {
        Zero::Greater => compare_greater(format, a, 0, fpcr, flags),
        Zero::GreaterEqual => compare_greater_equal(format, a, 0, fpcr, flags),
        Zero::Equal => compare_equal(format, a, 0, fpcr, flags),
        Zero::LessEqual => compare_greater_equal(format, 0, a, fpcr, flags),
        Zero::Less => compare_greater(format, 0, a, fpcr, flags),
    };
    select(held, format.width_mask())
}

fn fixed_point(format: Format, fraction_bits: u32, unsigned: bool) -> FixedPoint {
    FixedPoint { width: format.total_bits(), fraction_bits, unsigned }
}

fn un(env: Environment, op: Un, a: u64, flags: &mut u32) -> u64 {
    let Environment { format, fpcr } = env;
    match op {
        Un::Abs => abs(format, a),
        Un::Neg => negate(format, a),
        Un::Sqrt => sqrt(format, a, fpcr, flags),
        Un::Round(rounding, exact) => round_int(format, a, rounding, exact, fpcr, flags),
        Un::ToInteger(rounding, unsigned, bits) => {
            to_fixed(format, a, fixed_point(format, bits, unsigned), rounding, fpcr, flags)
        }
        Un::FromInteger(unsigned, bits) => {
            from_fixed(format, a, fixed_point(format, bits, unsigned), fpcr_rounding(fpcr), fpcr, flags)
        }
        Un::ReciprocalEstimate => recip_estimate(format, a, fpcr, flags),
        Un::RsqrtEstimate => rsqrt_estimate(format, a, fpcr, flags),
        Un::ReciprocalExponent => recip_exponent(format, a, fpcr, flags),
        Un::CompareZero(kind) => compare_zero(env, kind, a, flags),
    }
}

struct Binary<'a> {
    environment: Environment,
    op: Bin,
    element: Option<u64>,
    flags: &'a mut u32,
}

impl LaneFn for Binary<'_> {
    #[expect(clippy::inline_always)]
    #[inline(always)]
    fn lane<const BITS: u32>(&mut self, a: u64, b: u64, accumulator: u64) -> u64 {
        let second = self.element.unwrap_or(b);
        bin(lane_environment::<BITS>(self.environment), self.op, (a, second), accumulator, self.flags)
    }
}

#[expect(clippy::inline_always)]
#[inline(always)]
fn binary_lanes<const BITS: u32>(
    environment: Environment,
    op: Bin,
    operands: (&Quad, &Quad, &Quad),
    (element, lanes): (Option<u64>, u32),
    flags: &mut u32,
) -> Quad {
    map_quad::<BITS, _>(&mut PerLane(Binary { environment, op, element, flags }), operands, lanes)
}

fn map_bin<const BITS: u32>(
    environment: Environment,
    op: Bin,
    operands: (&Quad, &Quad, &Quad),
    position: (Option<u64>, u32),
    flags: &mut u32,
) -> Quad {
    match op {
        Bin::Add => binary_lanes::<BITS>(environment, Bin::Add, operands, position, flags),
        Bin::Sub => binary_lanes::<BITS>(environment, Bin::Sub, operands, position, flags),
        Bin::Mul => binary_lanes::<BITS>(environment, Bin::Mul, operands, position, flags),
        _ => binary_lanes::<BITS>(environment, op, operands, position, flags),
    }
}

fn map_pair<const BITS: u32>(
    environment: Environment,
    op: Bin,
    (n, m): (&Quad, &Quad),
    lanes: u32,
    flags: &mut u32,
) -> Quad {
    let env = lane_environment::<BITS>(environment);
    let mut result = ZERO;
    let half = lanes.wrapping_shr(1);
    let mut index = 0;
    while index < lanes {
        let (source, offset) = if index < half { (n, index) } else { (m, index.wrapping_sub(half)) };
        let slot = offset.wrapping_mul(PAIR_STEP);
        let pair = (get::<BITS>(source, slot), get::<BITS>(source, slot.wrapping_add(1)));
        put::<BITS>(&mut result, index, bin(env, op, pair, 0, flags));
        index = index.wrapping_add(1);
    }
    result
}

struct Unary<'a> {
    environment: Environment,
    op: Un,
    flags: &'a mut u32,
}

impl LaneFn for Unary<'_> {
    #[expect(clippy::inline_always)]
    #[inline(always)]
    fn lane<const BITS: u32>(&mut self, a: u64, _b: u64, _accumulator: u64) -> u64 {
        un(self.environment, self.op, a, self.flags)
    }
}

fn map_un<const BITS: u32>(environment: Environment, op: Un, n: &Quad, lanes: u32, flags: &mut u32) -> Quad {
    map_quad::<BITS, _>(&mut PerLane(Unary { environment, op, flags }), (n, &ZERO, &ZERO), lanes)
}

const fn lane_environment<const BITS: u32>(environment: Environment) -> Environment {
    Environment { format: if BITS == BITS_DOUBLE { DOUBLE } else { SINGLE }, fpcr: environment.fpcr }
}

fn environment<M: Memory>(cx: &Context<'_, M>, double: bool) -> Environment {
    Environment { format: if double { DOUBLE } else { SINGLE }, fpcr: cx.regs.fpcr }
}

fn raise<M: Memory>(cx: &mut Context<'_, M>, flags: u32) {
    cx.regs.fpsr |= flags;
}

fn lanes_for(is_scalar: bool, wide: bool, double: bool) -> u32 {
    if is_scalar {
        1
    } else if double {
        LANES_WIDE_DOUBLE
    } else if wide {
        LANES_WIDE_SINGLE
    } else {
        LANES_NARROW_SINGLE
    }
}

const fn plain(op: Bin) -> ThreeSame {
    ThreeSame { op, pair: false, scalar: false }
}

const fn scalar_form(op: Bin) -> ThreeSame {
    ThreeSame { op, pair: false, scalar: true }
}

const fn paired(op: Bin) -> ThreeSame {
    ThreeSame { op, pair: true, scalar: false }
}

fn three_same_info(unsigned: bool, second: bool, opcode: u32) -> Option<ThreeSame> {
    let entry = match (opcode, unsigned, second) {
        (OPCODE_MAXNM, false, false) => plain(Bin::MaxNum),
        (OPCODE_MAXNM, false, true) => plain(Bin::MinNum),
        (OPCODE_MAXNM, true, false) => paired(Bin::MaxNum),
        (OPCODE_MAXNM, true, true) => paired(Bin::MinNum),
        (OPCODE_FMLA, false, false) => plain(Bin::MultiplyAdd),
        (OPCODE_FMLA, false, true) => plain(Bin::MultiplySubtract),
        (OPCODE_ADD, false, false) => plain(Bin::Add),
        (OPCODE_ADD, false, true) => plain(Bin::Sub),
        (OPCODE_ADD, true, false) => paired(Bin::Add),
        (OPCODE_ADD, true, true) => scalar_form(Bin::AbsDiff),
        (OPCODE_MULX, false, false) => scalar_form(Bin::Mulx),
        (OPCODE_MULX, true, false) => plain(Bin::Mul),
        (OPCODE_COMPARE_EQUAL, false, false) => scalar_form(Bin::CompareEqual),
        (OPCODE_COMPARE_EQUAL, true, false) => scalar_form(Bin::CompareGreaterEqual),
        (OPCODE_COMPARE_EQUAL, true, true) => scalar_form(Bin::CompareGreater),
        (OPCODE_ABSOLUTE_COMPARE, true, false) => scalar_form(Bin::AbsGreaterEqual),
        (OPCODE_ABSOLUTE_COMPARE, true, true) => scalar_form(Bin::AbsGreater),
        (OPCODE_MAX, false, false) => plain(Bin::Max),
        (OPCODE_MAX, false, true) => plain(Bin::Min),
        (OPCODE_MAX, true, false) => paired(Bin::Max),
        (OPCODE_MAX, true, true) => paired(Bin::Min),
        (OPCODE_STEP, false, false) => scalar_form(Bin::ReciprocalStep),
        (OPCODE_STEP, false, true) => scalar_form(Bin::RsqrtStep),
        (OPCODE_STEP, true, false) => plain(Bin::Div),
        _ => return None,
    };
    Some(entry)
}

fn three_same_any<M: Memory>(cx: &mut Context<'_, M>, word: u32, is_scalar: bool) -> Exit {
    let wide = WIDE.is_set(word);
    let double = ODD_ROUNDING_SIZE.is_set(word);
    let Some(info) = three_same_info(UNSIGNED.is_set(word), SELECT_SECOND.is_set(word), THREE_SAME_OPCODE.get(word))
    else {
        return cx.illegal(word);
    };
    if (is_scalar && !info.scalar) || (!is_scalar && double && !wide) {
        return cx.illegal(word);
    }
    let destination = rd(word);
    let (n, m, accumulator) = (read(cx, rn(word)), read(cx, rm(word)), read(cx, destination));
    let env = environment(cx, double);
    let lanes = lanes_for(is_scalar, wide, double);
    let mut flags = 0;
    let result = match (double, info.pair) {
        (true, true) => map_pair::<BITS_DOUBLE>(env, info.op, (&n, &m), lanes, &mut flags),
        (false, true) => map_pair::<BITS_WORD>(env, info.op, (&n, &m), lanes, &mut flags),
        (true, false) => {
            map_bin::<BITS_DOUBLE>(env, info.op, (&n, &m, &accumulator), (None, lanes), &mut flags)
        }
        (false, false) => map_bin::<BITS_WORD>(env, info.op, (&n, &m, &accumulator), (None, lanes), &mut flags),
    };
    write(cx, destination, result);
    raise(cx, flags);
    Exit::Next
}

pub fn three_same<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    three_same_any(cx, word, false)
}

pub fn scalar_three_same<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    three_same_any(cx, word, true)
}

const fn vector_misc(op: Un) -> Misc {
    Misc { op, form: Form::Vector }
}

const fn either_misc(op: Un) -> Misc {
    Misc { op, form: Form::Both }
}

const fn to_integer(unsigned: bool, rounding: Rounding) -> Misc {
    either_misc(Un::ToInteger(rounding, unsigned, 0))
}

fn misc_info(unsigned: bool, second: bool, opcode: u32, fpcr: u32) -> Option<Misc> {
    let current = fpcr_rounding(fpcr);
    let entry = match (opcode, unsigned, second) {
        (MISC_FRINT_NEAREST, false, false) => vector_misc(Un::Round(Rounding::TieEven, false)),
        (MISC_FRINT_NEAREST, false, true) => vector_misc(Un::Round(Rounding::PosInf, false)),
        (MISC_FRINT_NEAREST, true, false) => vector_misc(Un::Round(Rounding::TieAway, false)),
        (MISC_FRINT_MINUS, false, false) => vector_misc(Un::Round(Rounding::NegInf, false)),
        (MISC_FRINT_MINUS, false, true) => vector_misc(Un::Round(Rounding::Zero, false)),
        (MISC_FRINT_MINUS, true, false) => vector_misc(Un::Round(current, true)),
        (MISC_FRINT_MINUS, true, true) => vector_misc(Un::Round(current, false)),
        (MISC_CONVERT_NEAREST, _, false) => to_integer(unsigned, Rounding::TieEven),
        (MISC_CONVERT_NEAREST, _, true) => to_integer(unsigned, Rounding::PosInf),
        (MISC_CONVERT_MINUS, _, false) => to_integer(unsigned, Rounding::NegInf),
        (MISC_CONVERT_MINUS, _, true) => to_integer(unsigned, Rounding::Zero),
        (MISC_CONVERT_AWAY, _, false) => to_integer(unsigned, Rounding::TieAway),
        (MISC_FIXED_ESTIMATE, _, false) => either_misc(Un::FromInteger(unsigned, 0)),
        (MISC_FIXED_ESTIMATE, false, true) => either_misc(Un::ReciprocalEstimate),
        (MISC_FIXED_ESTIMATE, true, true) => either_misc(Un::RsqrtEstimate),
        (MISC_SQRT_EXPONENT, false, true) => Misc { op: Un::ReciprocalExponent, form: Form::Scalar },
        (MISC_SQRT_EXPONENT, true, true) => vector_misc(Un::Sqrt),
        (MISC_COMPARE_GREATER, _, true) => {
            either_misc(Un::CompareZero(if unsigned { Zero::GreaterEqual } else { Zero::Greater }))
        }
        (MISC_COMPARE_EQUAL, _, true) => {
            either_misc(Un::CompareZero(if unsigned { Zero::LessEqual } else { Zero::Equal }))
        }
        (MISC_COMPARE_LESS, false, true) => either_misc(Un::CompareZero(Zero::Less)),
        (MISC_ABS_NEG, false, true) => vector_misc(Un::Abs),
        (MISC_ABS_NEG, true, true) => vector_misc(Un::Neg),
        _ => return None,
    };
    Some(entry)
}

fn narrow_convert<const TO: u32, const FROM: u32>(
    env: Environment,
    format: (Format, Format),
    n: &Quad,
    rounding: Rounding,
    flags: &mut u32,
) -> u64 {
    let (to, from) = format;
    let mut packed = [0_u64; 1];
    let mut index = 0;
    while index < lane_total::<FROM>() {
        let value = convert(to, from, get::<FROM>(n, index), rounding, env.fpcr, flags);
        put::<TO>(&mut packed, index, value);
        index = index.wrapping_add(1);
    }
    packed[0]
}

fn long_convert<const TO: u32, const FROM: u32>(
    env: Environment,
    format: (Format, Format),
    (n, upper): (&Quad, bool),
    flags: &mut u32,
) -> Quad {
    let (to, from) = format;
    let source = [half_of(n, upper)];
    let rounding = fpcr_rounding(env.fpcr);
    let mut result = ZERO;
    let mut index = 0;
    while index < lane_total::<TO>() {
        let value = convert(to, from, get::<FROM>(&source, index), rounding, env.fpcr, flags);
        put::<TO>(&mut result, index, value);
        index = index.wrapping_add(1);
    }
    result
}

fn convert_precision<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let (unsigned, double) = (UNSIGNED.is_set(word), ODD_ROUNDING_SIZE.is_set(word));
    let wide = WIDE.is_set(word);
    let n = read(cx, rn(word));
    let env = environment(cx, double);
    let mut flags = 0;
    if MISC_OPCODE.get(word) == MISC_LONG {
        if unsigned {
            return cx.illegal(word);
        }
        let result = if double {
            long_convert::<BITS_DOUBLE, BITS_WORD>(env, (DOUBLE, SINGLE), (&n, wide), &mut flags)
        } else {
            long_convert::<BITS_WORD, BITS_HALF>(env, (SINGLE, HALF), (&n, wide), &mut flags)
        };
        write(cx, rd(word), result);
    } else if unsigned {
        if !double {
            return cx.illegal(word);
        }
        let packed =
            narrow_convert::<BITS_WORD, BITS_DOUBLE>(env, (SINGLE, DOUBLE), &n, Rounding::Odd, &mut flags);
        write_narrowed(cx, rd(word), wide, packed);
    } else {
        let rounding = fpcr_rounding(env.fpcr);
        let packed = if double {
            narrow_convert::<BITS_WORD, BITS_DOUBLE>(env, (SINGLE, DOUBLE), &n, rounding, &mut flags)
        } else {
            narrow_convert::<BITS_HALF, BITS_WORD>(env, (HALF, SINGLE), &n, rounding, &mut flags)
        };
        write_narrowed(cx, rd(word), wide, packed);
    }
    raise(cx, flags);
    Exit::Next
}

fn is_precision_conversion(word: u32) -> bool {
    let opcode = MISC_OPCODE.get(word);
    !SELECT_SECOND.is_set(word) && (opcode == MISC_NARROW || opcode == MISC_LONG)
}

fn map_un_by_width(env: Environment, op: Un, n: &Quad, double: bool, lanes: u32, flags: &mut u32) -> Quad {
    if double {
        map_un::<BITS_DOUBLE>(env, op, n, lanes, flags)
    } else {
        map_un::<BITS_WORD>(env, op, n, lanes, flags)
    }
}

pub fn two_register_misc<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if is_precision_conversion(word) {
        return convert_precision(cx, word);
    }
    let wide = WIDE.is_set(word);
    let double = ODD_ROUNDING_SIZE.is_set(word);
    let Some(info) = misc_info(UNSIGNED.is_set(word), SELECT_SECOND.is_set(word), MISC_OPCODE.get(word), cx.regs.fpcr)
    else {
        return cx.illegal(word);
    };
    if info.form == Form::Scalar || (double && !wide) {
        return cx.illegal(word);
    }
    let n = read(cx, rn(word));
    let env = environment(cx, double);
    let mut flags = 0;
    let lanes = lanes_for(false, wide, double);
    let result = map_un_by_width(env, info.op, &n, double, lanes, &mut flags);
    write(cx, rd(word), result);
    raise(cx, flags);
    Exit::Next
}

pub fn scalar_two_register_misc<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let unsigned = UNSIGNED.is_set(word);
    let second = SELECT_SECOND.is_set(word);
    let double = ODD_ROUNDING_SIZE.is_set(word);
    let n = read(cx, rn(word));
    let env = environment(cx, double);
    let mut flags = 0;
    if unsigned && !second && MISC_OPCODE.get(word) == MISC_NARROW {
        if !double {
            return cx.illegal(word);
        }
        let value = convert(SINGLE, DOUBLE, n[0], Rounding::Odd, env.fpcr, &mut flags);
        write_scalar(cx, rd(word), value);
        raise(cx, flags);
        return Exit::Next;
    }
    let Some(info) = misc_info(unsigned, second, MISC_OPCODE.get(word), cx.regs.fpcr) else {
        return cx.illegal(word);
    };
    if info.form == Form::Vector {
        return cx.illegal(word);
    }
    let result = map_un_by_width(env, info.op, &n, double, 1, &mut flags);
    write(cx, rd(word), result);
    raise(cx, flags);
    Exit::Next
}

fn word_pair(n: &Quad, first: u32) -> (u64, u64) {
    (get::<BITS_WORD>(n, first), get::<BITS_WORD>(n, first.wrapping_add(1)))
}

pub fn across_lanes<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if !UNSIGNED.is_set(word) || !WIDE.is_set(word) || ODD_ROUNDING_SIZE.is_set(word) {
        return cx.illegal(word);
    }
    let second = SELECT_SECOND.is_set(word);
    let op = match (MISC_OPCODE.get(word) == ACROSS_MAXNM, second) {
        (true, true) => Bin::MinNum,
        (true, false) => Bin::MaxNum,
        (false, true) => Bin::Min,
        (false, false) => Bin::Max,
    };
    let n = read(cx, rn(word));
    let env = environment(cx, false);
    let mut flags = 0;
    let low = bin(env, op, word_pair(&n, ACROSS_PAIR_FIRST), 0, &mut flags);
    let high = bin(env, op, word_pair(&n, ACROSS_PAIR_SECOND), 0, &mut flags);
    let result = bin(env, op, (low, high), 0, &mut flags);
    write_scalar(cx, rd(word), result);
    raise(cx, flags);
    Exit::Next
}

pub fn scalar_pairwise<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if !UNSIGNED.is_set(word) {
        return cx.illegal(word);
    }
    let second = SELECT_SECOND.is_set(word);
    let op = match (MISC_OPCODE.get(word), second) {
        (PAIRWISE_MAXNM, true) => Bin::MinNum,
        (PAIRWISE_MAXNM, false) => Bin::MaxNum,
        (PAIRWISE_ADD, false) => Bin::Add,
        (PAIRWISE_MAX, true) => Bin::Min,
        (PAIRWISE_MAX, false) => Bin::Max,
        _ => return cx.illegal(word),
    };
    let n = read(cx, rn(word));
    let double = ODD_ROUNDING_SIZE.is_set(word);
    let env = environment(cx, double);
    let mut flags = 0;
    let result = if double {
        bin(env, op, (get::<BITS_DOUBLE>(&n, 0), get::<BITS_DOUBLE>(&n, 1)), 0, &mut flags)
    } else {
        bin(env, op, (get::<BITS_WORD>(&n, 0), get::<BITS_WORD>(&n, 1)), 0, &mut flags)
    };
    write_scalar(cx, rd(word), result);
    raise(cx, flags);
    Exit::Next
}

pub fn shift_immediate<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let is_scalar = SCALAR.is_set(word);
    let wide = WIDE.is_set(word);
    let immh = IMMH.get(word);
    let double = immh & IMMH_DOUBLE != 0;
    if (!double && immh & IMMH_SINGLE == 0) || (double && !is_scalar && !wide) {
        return cx.illegal(word);
    }
    let fixed_bits = (if double { FIXED_BITS_DOUBLE } else { FIXED_BITS_SINGLE }).wrapping_sub(IMMHB.get(word));
    let unsigned = UNSIGNED.is_set(word);
    let op = if SHIFT_OPCODE.get(word) == FIXED_FROM_INTEGER {
        Un::FromInteger(unsigned, fixed_bits)
    } else {
        Un::ToInteger(Rounding::Zero, unsigned, fixed_bits)
    };
    let n = read(cx, rn(word));
    let env = environment(cx, double);
    let mut flags = 0;
    let result = map_un_by_width(env, op, &n, double, lanes_for(is_scalar, wide, double), &mut flags);
    write(cx, rd(word), result);
    raise(cx, flags);
    Exit::Next
}

pub fn indexed<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let is_scalar = SCALAR.is_set(word);
    let wide = WIDE.is_set(word);
    let unsigned = UNSIGNED.is_set(word);
    let op = match INDEXED_OPCODE.get(word) {
        INDEXED_FMLA if !unsigned => Bin::MultiplyAdd,
        INDEXED_FMLS if !unsigned => Bin::MultiplySubtract,
        INDEXED_FMUL => if unsigned { Bin::Mulx } else { Bin::Mul },
        _ => return cx.illegal(word),
    };
    let double = ELEMENT_SIZE.is_set(word);
    let low = ELEMENT_L.is_set(word);
    if !SELECT_SECOND.is_set(word) || (double && (low || (!is_scalar && !wide))) {
        return cx.illegal(word);
    }
    let destination = rd(word);
    let n = read(cx, rn(word));
    let source = read(cx, ELEMENT_REGISTER.get(word));
    let accumulator = read(cx, destination);
    let half = half_of(&source, ELEMENT_H.is_set(word));
    let env = environment(cx, double);
    let mut flags = 0;
    let lanes = lanes_for(is_scalar, wide, double);
    let result = if double {
        map_bin::<BITS_DOUBLE>(env, op, (&n, &ZERO, &accumulator), (Some(half), lanes), &mut flags)
    } else {
        let shift = if low { HALF_LANE_SHIFT } else { 0 };
        let element = half.wrapping_shr(shift) & u64::from(u32::MAX);
        map_bin::<BITS_WORD>(env, op, (&n, &ZERO, &accumulator), (Some(element), lanes), &mut flags)
    };
    write(cx, destination, result);
    raise(cx, flags);
    Exit::Next
}
