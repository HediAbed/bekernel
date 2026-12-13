use kwemu_state::Exit;
use kwemu_state::field::{BYTE_BITS, Field, ones, rd, rn};

use super::arith::{UNSIGNED, WIDE, set_qc};
use super::element::{
    exact, narrow_saturate, shift_left, shift_right, signed, truncate_wide,
};
use super::fp;
use super::halves::{LaneFn, PerLane, map_quad};
use super::lanes::{
    Narrow, Quad, SIZE_DOUBLE, ZERO, element_bits, get, half_of, lane_count, lane_total, per_narrow, per_size,
    put, read, write, write_narrowed,
};
use super::swar::{self, Shift};
use crate::context::Context;
use crate::memory::Memory;

const IMMH: Field = Field::new(22, 19);
const IMMHB: Field = Field::new(22, 16);
const OPCODE: Field = Field::new(15, 11);
const FP_FIXED_FROM: u32 = 0b11100;
const FP_FIXED_TO: u32 = 0b11111;
const SSHR: u32 = 0b00000;
const SSRA: u32 = 0b00010;
const SRSHR: u32 = 0b00100;
const SRSRA: u32 = 0b00110;
const SRI: u32 = 0b01000;
const SHL: u32 = 0b01010;
const SQSHLU: u32 = 0b01100;
const SQSHL: u32 = 0b01110;
const NARROW_FIRST: u32 = 0b10000;
const NARROW_LAST: u32 = 0b10011;
const SHIFT_LONG: u32 = 0b10100;
const SATURATING_LEFT_FIRST: u32 = 0b01100;
const LEFT_FIRST: u32 = 0b01010;
const TOP_BIT_INDEX: u32 = 31;
const NARROW_KIND_SHIFT: u32 = 1;
const NARROW_UNSIGNED_SOURCE: u32 = 0b1000;
const NARROW_SATURATING: u32 = 0b1001;
const NARROW_BYTES: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShiftOp {
    SignedShiftRight,
    UnsignedShiftRight,
    SignedShiftRightAccumulate,
    UnsignedShiftRightAccumulate,
    SignedRoundingShiftRight,
    UnsignedRoundingShiftRight,
    SignedRoundingShiftRightAccumulate,
    UnsignedRoundingShiftRightAccumulate,
    ShiftRightInsert,
    ShiftLeft,
    ShiftLeftInsert,
    SignedSaturatingShiftLeftUnsigned,
    SignedSaturatingShiftLeft,
    UnsignedSaturatingShiftLeft,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NarrowKind {
    Truncate,
    SignedSaturate,
    UnsignedSaturate,
    SignedToUnsigned,
}

#[derive(Clone, Copy)]
struct Narrowing {
    kind: NarrowKind,
    round: bool,
}

impl Narrowing {
    const fn source_signed(self) -> bool {
        matches!(self.kind, NarrowKind::SignedSaturate | NarrowKind::SignedToUnsigned)
    }

    const fn destination_signed(self) -> bool {
        matches!(self.kind, NarrowKind::SignedSaturate)
    }
}

#[expect(clippy::inline_always)]
#[inline(always)]
fn shift_lane<const BITS: u32>(op: ShiftOp, (a, accumulator): (u64, u64), amount: u32, qc: &mut bool) -> u64 {
    let mask = ones(BITS);
    match op {
        ShiftOp::SignedShiftRight => shift_right::<BITS>(a, amount, true, false),
        ShiftOp::UnsignedShiftRight => shift_right::<BITS>(a, amount, false, false),
        ShiftOp::SignedShiftRightAccumulate => {
            accumulator.wrapping_add(shift_right::<BITS>(a, amount, true, false)) & mask
        }
        ShiftOp::UnsignedShiftRightAccumulate => {
            accumulator.wrapping_add(shift_right::<BITS>(a, amount, false, false)) & mask
        }
        ShiftOp::SignedRoundingShiftRight => shift_right::<BITS>(a, amount, true, true),
        ShiftOp::UnsignedRoundingShiftRight => shift_right::<BITS>(a, amount, false, true),
        ShiftOp::SignedRoundingShiftRightAccumulate => {
            accumulator.wrapping_add(shift_right::<BITS>(a, amount, true, true)) & mask
        }
        ShiftOp::UnsignedRoundingShiftRightAccumulate => {
            accumulator.wrapping_add(shift_right::<BITS>(a, amount, false, true)) & mask
        }
        ShiftOp::ShiftRightInsert => {
            let kept = if amount >= BITS { 0 } else { mask.wrapping_shr(amount) };
            (accumulator & !kept) | (shift_right::<BITS>(a, amount, false, false) & kept)
        }
        ShiftOp::ShiftLeft => a.wrapping_shl(amount) & mask,
        ShiftOp::ShiftLeftInsert => {
            let moved = mask.wrapping_shl(amount) & mask;
            (accumulator & !moved) | (a.wrapping_shl(amount) & mask)
        }
        ShiftOp::SignedSaturatingShiftLeftUnsigned => {
            if signed::<BITS>(a) < 0 {
                *qc = true;
                0
            } else {
                shift_left::<BITS>(a, amount, (false, true), qc)
            }
        }
        ShiftOp::SignedSaturatingShiftLeft => shift_left::<BITS>(a, amount, (true, true), qc),
        ShiftOp::UnsignedSaturatingShiftLeft => shift_left::<BITS>(a, amount, (false, true), qc),
    }
}

struct ShiftLane<'a> {
    op: ShiftOp,
    amount: u32,
    qc: &'a mut bool,
}

impl LaneFn for ShiftLane<'_> {
    #[expect(clippy::inline_always)]
    #[inline(always)]
    fn lane<const BITS: u32>(&mut self, a: u64, _b: u64, accumulator: u64) -> u64 {
        shift_lane::<BITS>(self.op, (a, accumulator), self.amount, self.qc)
    }
}

const fn word_shift(op: ShiftOp) -> Option<Shift> {
    Some(match op {
        ShiftOp::SignedShiftRight => Shift::SignedRight,
        ShiftOp::UnsignedShiftRight => Shift::UnsignedRight,
        ShiftOp::SignedShiftRightAccumulate => Shift::SignedRightAccumulate,
        ShiftOp::UnsignedShiftRightAccumulate => Shift::UnsignedRightAccumulate,
        ShiftOp::SignedRoundingShiftRight => Shift::SignedRoundingRight,
        ShiftOp::UnsignedRoundingShiftRight => Shift::UnsignedRoundingRight,
        ShiftOp::SignedRoundingShiftRightAccumulate => Shift::SignedRoundingRightAccumulate,
        ShiftOp::UnsignedRoundingShiftRightAccumulate => Shift::UnsignedRoundingRightAccumulate,
        ShiftOp::ShiftRightInsert => Shift::RightInsert,
        ShiftOp::ShiftLeft => Shift::Left,
        ShiftOp::ShiftLeftInsert => Shift::LeftInsert,
        _ => return None,
    })
}

fn shift_lanes<const BITS: u32>(
    op: ShiftOp,
    (n, accumulator): (&Quad, &Quad),
    amount: u32,
    lanes: u32,
    qc: &mut bool,
) -> Quad {
    let size = BITS.trailing_zeros().wrapping_sub(BYTE_BITS.trailing_zeros());
    let lane = swar::Lane::of(size);
    match op {
        ShiftOp::ShiftLeft => return swar::left_quad(lane, n, (amount, lanes)),
        ShiftOp::UnsignedShiftRight => return swar::unsigned_right_quad(lane, n, (amount, lanes)),
        ShiftOp::SignedShiftRight => return swar::signed_right_quad(lane, n, (amount, lanes)),
        _ => {}
    }
    if let Some(shift) = word_shift(op) {
        return swar::shift_quad(shift, size, (n, accumulator), (amount, lanes));
    }
    map_quad::<BITS, _>(&mut PerLane(ShiftLane { op, amount, qc }), (n, &ZERO, accumulator), lanes)
}

fn narrow_shift<const BITS: u32, const WIDE_BITS: u32>(
    how: Narrowing,
    n: &Quad,
    amount: u32,
    (lanes, qc): (u32, &mut bool),
) -> u64 {
    let mut packed = [0_u64; 1];
    let mut index = 0;
    while index < lane_total::<WIDE_BITS>() {
        let shifted = shift_right::<WIDE_BITS>(get::<WIDE_BITS>(n, index), amount, how.source_signed(), how.round);
        let value = if index >= lanes {
            0
        } else if how.kind != NarrowKind::Truncate {
            narrow_saturate::<BITS, WIDE_BITS>(shifted, how.source_signed(), how.destination_signed(), qc)
        } else {
            shifted & ones(BITS)
        };
        put::<BITS>(&mut packed, index, value);
        index = index.wrapping_add(1);
    }
    packed[0]
}

fn long_shift<const BITS: u32, const WIDE_BITS: u32>(n: &Quad, upper: bool, signed_value: bool, amount: u32) -> Quad {
    let source = [half_of(n, upper)];
    let mut result = ZERO;
    let mut index = 0;
    while index < lane_total::<WIDE_BITS>() {
        let widened = truncate_wide::<WIDE_BITS>(exact::<BITS>(get::<BITS>(&source, index), signed_value));
        put::<WIDE_BITS>(&mut result, index, widened.wrapping_shl(amount) & ones(WIDE_BITS));
        index = index.wrapping_add(1);
    }
    result
}

fn same_size_op(opcode: u32, unsigned: bool) -> Option<ShiftOp> {
    match opcode {
        SSHR => Some(if unsigned { ShiftOp::UnsignedShiftRight } else { ShiftOp::SignedShiftRight }),
        SSRA => Some(if unsigned {
            ShiftOp::UnsignedShiftRightAccumulate
        } else {
            ShiftOp::SignedShiftRightAccumulate
        }),
        SRSHR => Some(if unsigned {
            ShiftOp::UnsignedRoundingShiftRight
        } else {
            ShiftOp::SignedRoundingShiftRight
        }),
        SRSRA => Some(if unsigned {
            ShiftOp::UnsignedRoundingShiftRightAccumulate
        } else {
            ShiftOp::SignedRoundingShiftRightAccumulate
        }),
        SRI if unsigned => Some(ShiftOp::ShiftRightInsert),
        SHL => Some(if unsigned { ShiftOp::ShiftLeftInsert } else { ShiftOp::ShiftLeft }),
        SQSHLU if unsigned => Some(ShiftOp::SignedSaturatingShiftLeftUnsigned),
        SQSHL => Some(if unsigned {
            ShiftOp::UnsignedSaturatingShiftLeft
        } else {
            ShiftOp::SignedSaturatingShiftLeft
        }),
        _ => None,
    }
}

fn same_size<M: Memory>(cx: &mut Context<'_, M>, word: u32, op: ShiftOp, is_scalar: bool) -> Exit {
    let size = immh_size(word);
    let opcode = OPCODE.get(word);
    let wide = WIDE.is_set(word);
    if is_scalar {
        if opcode < SATURATING_LEFT_FIRST && size != SIZE_DOUBLE {
            return cx.illegal(word);
        }
    } else if size == SIZE_DOUBLE && !wide {
        return cx.illegal(word);
    }
    let lanes = if is_scalar { 1 } else { lane_count(wide, size) };
    let esize = element_bits(size);
    let immhb = IMMHB.get(word);
    let amount = if opcode >= LEFT_FIRST { immhb.wrapping_sub(esize) } else { esize.wrapping_add(esize).wrapping_sub(immhb) };
    let destination = rd(word);
    let (n, accumulator) = (read(cx, rn(word)), read(cx, destination));
    let mut qc = false;
    let result = per_size!(size, shift_lanes(op, (&n, &accumulator), amount, lanes, &mut qc));
    write(cx, destination, result);
    set_qc(cx, qc);
    Exit::Next
}

fn immh_size(word: u32) -> u32 {
    TOP_BIT_INDEX.wrapping_sub(IMMH.get(word).leading_zeros())
}

fn narrowing_of(word: u32, is_scalar: bool) -> Option<Narrowing> {
    let opcode = OPCODE.get(word);
    let unsigned = UNSIGNED.is_set(word);
    let round = opcode & 1 != 0;
    match opcode.wrapping_shr(NARROW_KIND_SHIFT) {
        NARROW_UNSIGNED_SOURCE if unsigned => {
            Some(Narrowing { kind: NarrowKind::SignedToUnsigned, round })
        }
        NARROW_UNSIGNED_SOURCE if !is_scalar => {
            Some(Narrowing { kind: NarrowKind::Truncate, round })
        }
        NARROW_SATURATING => {
            Some(Narrowing {
            kind: if unsigned { NarrowKind::UnsignedSaturate } else { NarrowKind::SignedSaturate },
            round,
        })
        }
        _ => None,
    }
}

fn narrowing_shift<M: Memory>(cx: &mut Context<'_, M>, word: u32, is_scalar: bool) -> Exit {
    let size = immh_size(word);
    let (Some(width), Some(how)) = (Narrow::of(size), narrowing_of(word, is_scalar)) else {
        return cx.illegal(word);
    };
    let esize = element_bits(size);
    let amount = esize.wrapping_add(esize).wrapping_sub(IMMHB.get(word));
    let lanes = if is_scalar { 1 } else { NARROW_BYTES.wrapping_shr(size) };
    let n = read(cx, rn(word));
    let mut qc = false;
    let packed = per_narrow!(width, narrow_shift(how, &n, amount, (lanes, &mut qc)));
    if is_scalar {
        write(cx, rd(word), [packed, 0]);
    } else {
        write_narrowed(cx, rd(word), WIDE.is_set(word), packed);
    }
    set_qc(cx, qc);
    Exit::Next
}

fn lengthening_shift<M: Memory>(cx: &mut Context<'_, M>, word: u32, is_scalar: bool) -> Exit {
    let size = immh_size(word);
    let Some(width) = Narrow::of(size) else {
        return cx.illegal(word);
    };
    if is_scalar {
        return cx.illegal(word);
    }
    let amount = IMMHB.get(word).wrapping_sub(element_bits(size));
    let n = read(cx, rn(word));
    let result = per_narrow!(width, long_shift(&n, WIDE.is_set(word), !UNSIGNED.is_set(word), amount));
    write(cx, rd(word), result);
    Exit::Next
}

pub fn shift_immediate<M: Memory>(cx: &mut Context<'_, M>, word: u32, is_scalar: bool) -> Exit {
    let opcode = OPCODE.get(word);
    if IMMH.get(word) == 0 {
        return cx.illegal(word);
    }
    if opcode == FP_FIXED_FROM || opcode == FP_FIXED_TO {
        return fp::shift_immediate(cx, word);
    }
    if let Some(op) = same_size_op(opcode, UNSIGNED.is_set(word)) {
        return same_size(cx, word, op, is_scalar);
    }
    if (NARROW_FIRST..=NARROW_LAST).contains(&opcode) {
        narrowing_shift(cx, word, is_scalar)
    } else if opcode == SHIFT_LONG {
        lengthening_shift(cx, word, is_scalar)
    } else {
        cx.illegal(word)
    }
}

#[cfg(test)]
mod tests {
    use super::super::lanes::{BITS_BYTE, BITS_DOUBLE, BITS_HALF, BITS_WORD};
    use super::super::samples::Samples;
    use super::*;

    const RIGHT_OPS: [ShiftOp; 8] = [
        ShiftOp::SignedShiftRight,
        ShiftOp::UnsignedShiftRight,
        ShiftOp::SignedShiftRightAccumulate,
        ShiftOp::UnsignedShiftRightAccumulate,
        ShiftOp::SignedRoundingShiftRight,
        ShiftOp::UnsignedRoundingShiftRight,
        ShiftOp::SignedRoundingShiftRightAccumulate,
        ShiftOp::UnsignedRoundingShiftRightAccumulate,
    ];
    const LEFT_OPS: [ShiftOp; 2] = [ShiftOp::ShiftLeft, ShiftOp::ShiftLeftInsert];
    const SAMPLES: u32 = 40;

    fn reference<const BITS: u32>(op: ShiftOp, (n, accumulator): (&Quad, &Quad), amount: u32, lanes: u32) -> Quad {
        let mut result = ZERO;
        let mut qc = false;
        let mut index = 0;
        while index < lanes {
            let operands = (get::<BITS>(n, index), get::<BITS>(accumulator, index));
            put::<BITS>(&mut result, index, shift_lane::<BITS>(op, operands, amount, &mut qc));
            index += 1;
        }
        result
    }

    fn check<const BITS: u32>(op: ShiftOp, amount: u32, samples: &mut Samples) {
        for _ in 0..SAMPLES {
            let (n, accumulator) = (samples.quad(), samples.quad());
            let total = u128::BITS / BITS;
            for lanes in [total, total / 2, 1] {
                let mut qc = false;
                let got = shift_lanes::<BITS>(op, (&n, &accumulator), amount, lanes, &mut qc);
                assert_eq!(got, reference::<BITS>(op, (&n, &accumulator), amount, lanes), "{op:?} bits {BITS} amount {amount} lanes {lanes}");
            }
        }
    }

    fn check_sizes(op: ShiftOp, right: bool, samples: &mut Samples) {
        let (first, extra) = if right { (1, 1) } else { (0, 0) };
        for amount in first..BITS_BYTE + extra {
            check::<BITS_BYTE>(op, amount, samples);
        }
        for amount in first..BITS_HALF + extra {
            check::<BITS_HALF>(op, amount, samples);
        }
        for amount in first..BITS_WORD + extra {
            check::<BITS_WORD>(op, amount, samples);
        }
        for amount in first..BITS_DOUBLE + extra {
            check::<BITS_DOUBLE>(op, amount, samples);
        }
    }

    #[test]
    fn word_tricks_match_the_lane_by_lane_shift_for_every_amount() {
        let mut samples = Samples::new();
        for op in RIGHT_OPS {
            check_sizes(op, true, &mut samples);
        }
        check_sizes(ShiftOp::ShiftRightInsert, true, &mut samples);
        for op in LEFT_OPS {
            check_sizes(op, false, &mut samples);
        }
    }
}
