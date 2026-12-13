use kwemu_state::Exit;
use kwemu_state::field::{Bit, Field, ones, rd, rm, rn};
use kwemu_state::Feature;

use super::arith::{SIZE, UNSIGNED, WIDE, set_qc};
use super::element::{Op2, doubling_mul_accumulate, doubling_mul_long, polynomial_multiply_byte, signed, truncate};
use super::halves::{LongFn, long_quad, long_quad_pure};
use super::lanes::{
    Narrow, Quad, SIZE_BYTE, SIZE_DOUBLE, SIZE_HALF, SIZE_WORD, duplicate, element, get, half_of, lane_count,
    lane_total, per_narrow, put, read, write, write_narrowed,
};
use crate::context::Context;
use crate::memory::Memory;
use crate::shared::clmul::clmul128;

const OPCODE: Field = Field::new(15, 12);
const INDEXED_LOW: Field = Field::new(19, 16);
const INDEXED_WORD_REGISTER: Field = Field::new(20, 16);
const INDEXED_H: Bit = Bit::new(11);
const INDEXED_L: Bit = Bit::new(21);
const INDEXED_M: Bit = Bit::new(20);
const ADDL: u32 = 0b0000;
const ADDW: u32 = 0b0001;
const SUBL: u32 = 0b0010;
const SUBW: u32 = 0b0011;
const ADDHN: u32 = 0b0100;
const ABAL: u32 = 0b0101;
const SUBHN: u32 = 0b0110;
const ABDL: u32 = 0b0111;
const MLAL: u32 = 0b1000;
const SQDMLAL: u32 = 0b1001;
const MLSL: u32 = 0b1010;
const SQDMLSL: u32 = 0b1011;
const MULL: u32 = 0b1100;
const SQDMULL: u32 = 0b1101;
const PMULL: u32 = 0b1110;
const INDEXED_FP_FMLA: u32 = 0b0001;
const INDEXED_FP_FMLS: u32 = 0b0101;
const INDEXED_FP_FMUL: u32 = 0b1001;
const INDEXED_MLA: u32 = 0b0000;
const INDEXED_MLS: u32 = 0b0100;
const INDEXED_MUL: u32 = 0b1000;
const INDEXED_MLAL: u32 = 0b0010;
const INDEXED_MLSL: u32 = 0b0110;
const INDEXED_MULL: u32 = 0b1010;
const INDEXED_SQDMLAL: u32 = 0b0011;
const INDEXED_SQDMLSL: u32 = 0b0111;
const INDEXED_SQDMULL: u32 = 0b1011;
const INDEXED_SQDMULH: u32 = 0b1100;
const INDEXED_SQRDMULH: u32 = 0b1101;
const INDEX_HALF_H_SHIFT: u32 = 2;
const INDEX_HALF_L_SHIFT: u32 = 1;
const INDEX_WORD_H_SHIFT: u32 = 1;
const NARROW_BYTES: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LongOp {
    AddLong,
    SubLong,
    AddWide,
    SubWide,
    AbsDiffAccumulate,
    AbsDiff,
    MulAccumulate,
    MulSubtract,
    Mul,
    DoublingAccumulate,
    DoublingSubtract,
    DoublingMul,
    Polynomial,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Indexed {
    Same(Op2),
    Long(LongOp),
}

fn multiply_wide<const BITS: u32, const WIDE_BITS: u32>(a: u64, b: u64, signed_value: bool) -> u64 {
    if signed_value {
        truncate::<WIDE_BITS>(signed::<BITS>(a).wrapping_mul(signed::<BITS>(b)))
    } else {
        a.wrapping_mul(b) & ones(WIDE_BITS)
    }
}

struct LongOperands<'a> {
    n: &'a Quad,
    m: &'a Quad,
    accumulator: &'a Quad,
}

fn widened<const BITS: u32>(value: u64, signed_value: bool) -> i64 {
    if signed_value { signed::<BITS>(value) } else { value.cast_signed() }
}

fn absolute_difference<const BITS: u32>(a: u64, b: u64, signed_value: bool) -> i64 {
    widened::<BITS>(a, signed_value).wrapping_sub(widened::<BITS>(b, signed_value)).wrapping_abs()
}

struct LongLane<'a> {
    op: LongOp,
    qc: &'a mut bool,
}

impl LongFn for LongLane<'_> {
    #[expect(clippy::inline_always)]
    #[inline(always)]
    fn lane<const BITS: u32, const WIDE: u32>(&mut self, narrow: (u64, u64), wide: (u64, u64)) -> u64 {
        let ((a, b), (_, accumulator)) = (narrow, wide);
        match self.op {
            LongOp::DoublingAccumulate => {
                doubling_mul_accumulate::<BITS, WIDE>(accumulator, (a, b), false, self.qc)
            }
            LongOp::DoublingSubtract => doubling_mul_accumulate::<BITS, WIDE>(accumulator, (a, b), true, self.qc),
            LongOp::DoublingMul => doubling_mul_long::<BITS, WIDE>(a, b, self.qc),
            _ => polynomial_multiply_byte(a, b),
        }
    }
}

struct AddSub<const SIGNED: bool> {
    subtract: bool,
    wide: bool,
}

impl<const SIGNED: bool> LongFn for AddSub<SIGNED> {
    #[expect(clippy::inline_always)]
    #[inline(always)]
    fn lane<const BITS: u32, const WIDE: u32>(&mut self, narrow: (u64, u64), wide: (u64, u64)) -> u64 {
        let first = if self.wide {
            widened::<WIDE>(wide.0, SIGNED)
        } else {
            widened::<BITS>(narrow.0, SIGNED)
        };
        let second = widened::<BITS>(narrow.1, SIGNED);
        truncate::<WIDE>(if self.subtract { first.wrapping_sub(second) } else { first.wrapping_add(second) })
    }
}

struct Difference<const SIGNED: bool> {
    accumulate: bool,
}

impl<const SIGNED: bool> LongFn for Difference<SIGNED> {
    #[expect(clippy::inline_always)]
    #[inline(always)]
    fn lane<const BITS: u32, const WIDE: u32>(&mut self, narrow: (u64, u64), wide: (u64, u64)) -> u64 {
        let difference = truncate::<WIDE>(absolute_difference::<BITS>(narrow.0, narrow.1, SIGNED));
        if self.accumulate { wide.1.wrapping_add(difference) } else { difference }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Accumulation {
    Plain,
    Added,
    Subtracted,
}

struct Product<const SIGNED: bool> {
    accumulation: Accumulation,
}

impl<const SIGNED: bool> LongFn for Product<SIGNED> {
    #[expect(clippy::inline_always)]
    #[inline(always)]
    fn lane<const BITS: u32, const WIDE: u32>(&mut self, narrow: (u64, u64), wide: (u64, u64)) -> u64 {
        let product = multiply_wide::<BITS, WIDE>(narrow.0, narrow.1, SIGNED);
        match self.accumulation {
            Accumulation::Plain => product,
            Accumulation::Added => wide.1.wrapping_add(product),
            Accumulation::Subtracted => wide.1.wrapping_sub(product),
        }
    }
}

fn long_op<const BITS: u32, const WIDE: u32>(
    op: LongOp,
    operands: &LongOperands<'_>,
    position: (bool, u32),
    (signed_value, qc): (bool, &mut bool),
) -> Quad {
    if signed_value {
        long_by_sign::<BITS, WIDE, true>(op, operands, position, qc)
    } else {
        long_by_sign::<BITS, WIDE, false>(op, operands, position, qc)
    }
}

fn long_by_sign<const BITS: u32, const WIDE: u32, const SIGNED: bool>(
    op: LongOp,
    operands: &LongOperands<'_>,
    (upper, lanes): (bool, u32),
    qc: &mut bool,
) -> Quad {
    let narrow = (half_of(operands.n, upper), half_of(operands.m, upper));
    let wide = (operands.n, operands.accumulator);
    match op {
        LongOp::AddLong | LongOp::SubLong => long_quad_pure::<BITS, WIDE, _>(
            &mut AddSub::<SIGNED> { subtract: op == LongOp::SubLong, wide: false },
            narrow,
            wide,
            lanes,
        ),
        LongOp::AddWide | LongOp::SubWide => long_quad_pure::<BITS, WIDE, _>(
            &mut AddSub::<SIGNED> { subtract: op == LongOp::SubWide, wide: true },
            narrow,
            wide,
            lanes,
        ),
        LongOp::AbsDiff | LongOp::AbsDiffAccumulate => long_quad_pure::<BITS, WIDE, _>(
            &mut Difference::<SIGNED> { accumulate: op == LongOp::AbsDiffAccumulate },
            narrow,
            wide,
            lanes,
        ),
        LongOp::Mul | LongOp::MulAccumulate | LongOp::MulSubtract => {
            let accumulation = match op {
                LongOp::Mul => Accumulation::Plain,
                LongOp::MulAccumulate => Accumulation::Added,
                _ => Accumulation::Subtracted,
            };
            long_quad_pure::<BITS, WIDE, _>(&mut Product::<SIGNED> { accumulation }, narrow, wide, lanes)
        }
        _ => long_quad::<BITS, WIDE, _>(&mut LongLane { op, qc }, narrow, wide, lanes),
    }
}

fn high_narrow<const BITS: u32, const WIDE_BITS: u32>(n: &Quad, m: &Quad, subtract: bool, round: bool) -> u64 {
    let mut packed = [0_u64; 1];
    let mut index = 0;
    while index < lane_total::<WIDE_BITS>() {
        let (a, b) = (get::<WIDE_BITS>(n, index), get::<WIDE_BITS>(m, index));
        let mut value = if subtract { a.wrapping_sub(b) } else { a.wrapping_add(b) } & ones(WIDE_BITS);
        if round {
            value = value.wrapping_add(1_u64.wrapping_shl(BITS.wrapping_sub(1))) & ones(WIDE_BITS);
        }
        put::<BITS>(&mut packed, index, value.wrapping_shr(BITS));
        index = index.wrapping_add(1);
    }
    packed[0]
}

fn long_by_width(
    op: LongOp,
    width: Narrow,
    operands: &LongOperands<'_>,
    position: (bool, u32),
    mode: (bool, &mut bool),
) -> Quad {
    per_narrow!(width, long_op(op, operands, position, mode))
}

fn three_different_op(opcode: u32, unsigned: bool) -> Option<LongOp> {
    match opcode {
        ADDL => Some(LongOp::AddLong),
        ADDW => Some(LongOp::AddWide),
        SUBL => Some(LongOp::SubLong),
        SUBW => Some(LongOp::SubWide),
        ABAL => Some(LongOp::AbsDiffAccumulate),
        ABDL => Some(LongOp::AbsDiff),
        MLAL => Some(LongOp::MulAccumulate),
        MLSL => Some(LongOp::MulSubtract),
        MULL => Some(LongOp::Mul),
        SQDMLAL if !unsigned => Some(LongOp::DoublingAccumulate),
        SQDMLSL if !unsigned => Some(LongOp::DoublingSubtract),
        SQDMULL if !unsigned => Some(LongOp::DoublingMul),
        PMULL if !unsigned => Some(LongOp::Polynomial),
        _ => None,
    }
}

const fn is_doubling(op: LongOp) -> bool {
    matches!(op, LongOp::DoublingAccumulate | LongOp::DoublingSubtract | LongOp::DoublingMul)
}

fn polynomial_long<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if !cx.isa().has(Feature::Pmull) {
        return cx.illegal(word);
    }
    let lane = u32::from(WIDE.is_set(word));
    let n = element(&read(cx, rn(word)), SIZE_DOUBLE, lane);
    let m = element(&read(cx, rm(word)), SIZE_DOUBLE, lane);
    write(cx, rd(word), clmul128(n, m));
    Exit::Next
}

fn high_narrow_instruction<M: Memory>(cx: &mut Context<'_, M>, word: u32, is_scalar: bool) -> Exit {
    let Some(width) = Narrow::of(SIZE.get(word)) else {
        return cx.illegal(word);
    };
    if is_scalar {
        return cx.illegal(word);
    }
    let (n, m) = (read(cx, rn(word)), read(cx, rm(word)));
    let subtract = OPCODE.get(word) == SUBHN;
    let round = UNSIGNED.is_set(word);
    let packed = per_narrow!(width, high_narrow(&n, &m, subtract, round));
    write_narrowed(cx, rd(word), WIDE.is_set(word), packed);
    Exit::Next
}

pub fn three_different<M: Memory>(cx: &mut Context<'_, M>, word: u32, is_scalar: bool) -> Exit {
    let wide = WIDE.is_set(word);
    let unsigned = UNSIGNED.is_set(word);
    let size = SIZE.get(word);
    let opcode = OPCODE.get(word);
    if opcode == ADDHN || opcode == SUBHN {
        return high_narrow_instruction(cx, word, is_scalar);
    }
    let Some(op) = three_different_op(opcode, unsigned) else {
        return cx.illegal(word);
    };
    if (is_scalar && !is_doubling(op)) || (is_doubling(op) && (size == SIZE_BYTE || size == SIZE_DOUBLE)) {
        return cx.illegal(word);
    }
    if op == LongOp::Polynomial {
        if size == SIZE_DOUBLE {
            return polynomial_long(cx, word);
        }
        if size != SIZE_BYTE {
            return cx.illegal(word);
        }
    }
    let Some(width) = Narrow::of(size) else {
        return cx.illegal(word);
    };
    let destination = rd(word);
    let (n, m, accumulator) = (read(cx, rn(word)), read(cx, rm(word)), read(cx, destination));
    let operands = LongOperands { n: &n, m: &m, accumulator: &accumulator };
    let lanes = if is_scalar { 1 } else { NARROW_BYTES.wrapping_shr(size) };
    let mut qc = false;
    let result = long_by_width(op, width, &operands, (wide && !is_scalar, lanes), (!unsigned, &mut qc));
    write(cx, destination, result);
    set_qc(cx, qc);
    Exit::Next
}

fn indexed_kind(opcode: u32, unsigned: bool, is_scalar: bool) -> Option<Indexed> {
    match opcode {
        INDEXED_MLA if unsigned && !is_scalar => Some(Indexed::Same(Op2::Mla)),
        INDEXED_MLS if unsigned && !is_scalar => Some(Indexed::Same(Op2::Mls)),
        INDEXED_MUL if !unsigned && !is_scalar => Some(Indexed::Same(Op2::Mul)),
        INDEXED_MLAL if !is_scalar => Some(Indexed::Long(LongOp::MulAccumulate)),
        INDEXED_MLSL if !is_scalar => Some(Indexed::Long(LongOp::MulSubtract)),
        INDEXED_MULL if !is_scalar => Some(Indexed::Long(LongOp::Mul)),
        INDEXED_SQDMLAL if !unsigned => Some(Indexed::Long(LongOp::DoublingAccumulate)),
        INDEXED_SQDMLSL if !unsigned => Some(Indexed::Long(LongOp::DoublingSubtract)),
        INDEXED_SQDMULL if !unsigned => Some(Indexed::Long(LongOp::DoublingMul)),
        INDEXED_SQDMULH if !unsigned => Some(Indexed::Same(Op2::DoublingMulHigh)),
        INDEXED_SQRDMULH if !unsigned => Some(Indexed::Same(Op2::RoundingDoublingMulHigh)),
        _ => None,
    }
}

fn indexed_position(word: u32, size: u32) -> Option<(u32, u32)> {
    let h = u32::from(INDEXED_H.is_set(word));
    let l = u32::from(INDEXED_L.is_set(word));
    match size {
        SIZE_HALF => Some((
            h.wrapping_shl(INDEX_HALF_H_SHIFT) | l.wrapping_shl(INDEX_HALF_L_SHIFT) | u32::from(INDEXED_M.is_set(word)),
            INDEXED_LOW.get(word),
        )),
        SIZE_WORD => Some((h.wrapping_shl(INDEX_WORD_H_SHIFT) | l, INDEXED_WORD_REGISTER.get(word))),
        _ => None,
    }
}

fn same_by_width(size: u32, op: Op2, operands: (&Quad, &Quad, &Quad), lanes: u32, qc: &mut bool) -> Quad {
    super::arith::map2_by_size(size, op, operands, lanes, qc)
}

pub fn indexed<M: Memory>(cx: &mut Context<'_, M>, word: u32, is_scalar: bool) -> Exit {
    let wide = WIDE.is_set(word);
    let unsigned = UNSIGNED.is_set(word);
    let size = SIZE.get(word);
    let opcode = OPCODE.get(word);
    if opcode == INDEXED_FP_FMLA || opcode == INDEXED_FP_FMLS || opcode == INDEXED_FP_FMUL {
        return super::fp::indexed(cx, word);
    }
    let Some(kind) = indexed_kind(opcode, unsigned, is_scalar) else {
        return cx.illegal(word);
    };
    let Some((index, register)) = indexed_position(word, size) else {
        return cx.illegal(word);
    };
    let destination = rd(word);
    let n = read(cx, rn(word));
    let m = duplicate(size, element(&read(cx, register), size, index));
    let accumulator = read(cx, destination);
    let mut qc = false;
    let result = match kind {
        Indexed::Same(op) => {
            let lanes = if is_scalar { 1 } else { lane_count(wide, size) };
            same_by_width(size, op, (&n, &m, &accumulator), lanes, &mut qc)
        }
        Indexed::Long(op) => {
            let Some(width) = Narrow::of(size) else {
                return cx.illegal(word);
            };
            let operands = LongOperands { n: &n, m: &m, accumulator: &accumulator };
            let lanes = if is_scalar { 1 } else { NARROW_BYTES.wrapping_shr(size) };
            long_by_width(op, width, &operands, (wide && !is_scalar, lanes), (!unsigned, &mut qc))
        }
    };
    write(cx, destination, result);
    set_qc(cx, qc);
    Exit::Next
}

#[cfg(test)]
mod tests {
    use super::super::element::{abs_diff, exact, truncate_wide};
    use super::super::lanes::{BITS_BYTE, BITS_HALF, BITS_WORD, BITS_DOUBLE, ZERO, put};
    use super::super::samples::Samples;
    use super::*;

    const OPS: [LongOp; 9] = [
        LongOp::AddLong,
        LongOp::SubLong,
        LongOp::AddWide,
        LongOp::SubWide,
        LongOp::AbsDiffAccumulate,
        LongOp::AbsDiff,
        LongOp::MulAccumulate,
        LongOp::MulSubtract,
        LongOp::Mul,
    ];
    const SAMPLES: u32 = 300;

    fn reference<const BITS: u32, const WIDE: u32>(
        op: LongOp,
        operands: &LongOperands<'_>,
        (upper, lanes): (bool, u32),
        signed_value: bool,
    ) -> Quad {
        let (narrow_n, narrow_m) = ([half_of(operands.n, upper)], [half_of(operands.m, upper)]);
        let mut result = ZERO;
        let mut index = 0;
        while index < lanes {
            let (a, b) = (get::<BITS>(&narrow_n, index), get::<BITS>(&narrow_m, index));
            let wide_n = get::<WIDE>(operands.n, index);
            let accumulator = get::<WIDE>(operands.accumulator, index);
            let (x, y) = (exact::<BITS>(a, signed_value), exact::<BITS>(b, signed_value));
            let mask = ones(WIDE);
            let product = if signed_value {
                truncate::<WIDE>(signed::<BITS>(a).wrapping_mul(signed::<BITS>(b)))
            } else {
                a.wrapping_mul(b) & mask
            };
            let value = match op {
                LongOp::AddLong => truncate_wide::<WIDE>(x + y),
                LongOp::SubLong => truncate_wide::<WIDE>(x - y),
                LongOp::AddWide => truncate_wide::<WIDE>(exact::<WIDE>(wide_n, signed_value) + y),
                LongOp::SubWide => truncate_wide::<WIDE>(exact::<WIDE>(wide_n, signed_value) - y),
                LongOp::AbsDiffAccumulate => {
                    accumulator.wrapping_add(truncate_wide::<WIDE>(abs_diff::<BITS>(a, b, signed_value))) & mask
                }
                LongOp::AbsDiff => truncate_wide::<WIDE>(abs_diff::<BITS>(a, b, signed_value)),
                LongOp::MulAccumulate => accumulator.wrapping_add(product) & mask,
                LongOp::MulSubtract => accumulator.wrapping_sub(product) & mask,
                _ => product,
            };
            put::<WIDE>(&mut result, index, value);
            index += 1;
        }
        result
    }

    fn check<const BITS: u32, const WIDE: u32>(samples: &mut Samples) {
        for _ in 0..SAMPLES {
            let (n, m, accumulator) = (samples.quad(), samples.quad(), samples.quad());
            let operands = LongOperands { n: &n, m: &m, accumulator: &accumulator };
            let total = u64::BITS / WIDE;
            for op in OPS {
                for signed_value in [false, true] {
                    for (upper, lanes) in [(false, total * 2), (true, total * 2), (false, 1)] {
                        let mut qc = false;
                        let got = long_op::<BITS, WIDE>(op, &operands, (upper, lanes), (signed_value, &mut qc));
                        let want = reference::<BITS, WIDE>(op, &operands, (upper, lanes), signed_value);
                        assert_eq!(got, want, "{op:?} {BITS} signed {signed_value} upper {upper} lanes {lanes}");
                    }
                }
            }
        }
    }

    #[test]
    fn widening_operations_match_the_exact_lane_by_lane_model() {
        let mut samples = Samples::new();
        check::<BITS_BYTE, BITS_HALF>(&mut samples);
        check::<BITS_HALF, BITS_WORD>(&mut samples);
        check::<BITS_WORD, BITS_DOUBLE>(&mut samples);
    }
}
