use kwemu_state::field::{BYTE_BITS, DOUBLE_WORD_BITS, ones};

use super::element::Op2;
use super::lanes::Quad;

const SIZE_MASK: u32 = 3;
const STAGE_MASKS: [u64; 3] = [0x00ff_00ff_00ff_00ff, 0x0000_ffff_0000_ffff, 0x0000_0000_ffff_ffff];
const BYTE_LANE: u32 = 8;
const HALF_LANE: u32 = 16;
const WORD_LANE: u32 = 32;
const FIRST_STAGE_BITS: u32 = BYTE_LANE;
const SIZE_HALF: u32 = 1;
const SIZE_WORD: u32 = 2;
const STAGE_STEP: u32 = 1;
const HALF_VECTOR_BITS: u32 = 32;
const LANE_ONES: [u64; 4] = [0x0101_0101_0101_0101, 0x0001_0001_0001_0001, 0x0000_0001_0000_0001, 1];

#[derive(Clone, Copy, Debug)]
pub struct Lane {
    bits: u32,
    ones: u64,
}

impl Lane {
    #[expect(clippy::inline_always)]
    #[inline(always)]
    #[must_use]
    pub const fn of(size: u32) -> Self {
        let size = size & SIZE_MASK;
        Self { bits: BYTE_BITS.wrapping_shl(size), ones: LANE_ONES[size as usize] }
    }

    const fn high(self) -> u64 {
        self.ones.wrapping_shl(self.bits.wrapping_sub(1))
    }

    const fn flags_to_lanes(self, flags: u64) -> u64 {
        flags.wrapping_shr(self.bits.wrapping_sub(1)).wrapping_mul(ones(self.bits))
    }

    const fn right_mask(self, amount: u32) -> u64 {
        self.ones.wrapping_mul(ones(self.bits).wrapping_shr(amount))
    }

    const fn left_mask(self, amount: u32) -> u64 {
        self.ones.wrapping_mul(ones(self.bits).wrapping_shl(amount) & ones(self.bits))
    }

    #[must_use]
    pub const fn keep(self, count: u32) -> u64 {
        ones(count.wrapping_mul(self.bits))
    }

    #[must_use]
    pub const fn per_half(self) -> u32 {
        DOUBLE_WORD_BITS / self.bits
    }
}

const fn stage_mask(bits: u32) -> u64 {
    STAGE_MASKS[(bits.trailing_zeros().wrapping_sub(FIRST_STAGE_BITS.trailing_zeros()) as usize) % STAGE_MASKS.len()]
}

const fn swap_groups(x: u64, bits: u32) -> u64 {
    let mask = stage_mask(bits);
    (x & mask).wrapping_shl(bits) | (x.wrapping_shr(bits) & mask)
}

const fn reverse_half<const BITS: u32>(mut x: u64, container_bits: u32) -> u64 {
    if BITS <= BYTE_LANE && container_bits > BYTE_LANE {
        x = swap_groups(x, BYTE_LANE);
    }
    if BITS <= HALF_LANE && container_bits > HALF_LANE {
        x = swap_groups(x, HALF_LANE);
    }
    if container_bits > WORD_LANE {
        x = swap_groups(x, WORD_LANE);
    }
    x
}

#[must_use]
pub const fn reverse(size: u32, container_bits: u32, n: &Quad) -> Quad {
    match size {
        0 => [reverse_half::<BYTE_LANE>(n[0], container_bits), reverse_half::<BYTE_LANE>(n[1], container_bits)],
        SIZE_HALF => [reverse_half::<HALF_LANE>(n[0], container_bits), reverse_half::<HALF_LANE>(n[1], container_bits)],
        _ => [reverse_half::<WORD_LANE>(n[0], container_bits), reverse_half::<WORD_LANE>(n[1], container_bits)],
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permute {
    Unzip,
    Transpose,
    Zip,
}

const fn spread<const BITS: u32>(value: u64) -> u64 {
    let mut x = value & ones(HALF_VECTOR_BITS);
    let mut stage = HALF_VECTOR_BITS.wrapping_shr(STAGE_STEP);
    while stage >= BITS {
        x = (x | x.wrapping_shl(stage)) & stage_mask(stage);
        stage = stage.wrapping_shr(1);
    }
    x
}

const fn compress<const BITS: u32>(value: u64, odd: bool) -> u64 {
    let mut x = value.wrapping_shr(if odd { BITS } else { 0 }) & stage_mask(BITS);
    let mut stage = BITS;
    while stage < HALF_VECTOR_BITS {
        x = (x | x.wrapping_shr(stage)) & stage_mask(stage.wrapping_shl(1));
        stage = stage.wrapping_shl(1);
    }
    x
}

const fn zip_words<const BITS: u32>(a: u64, b: u64) -> u64 {
    spread::<BITS>(a) | spread::<BITS>(b).wrapping_shl(BITS)
}

const fn unzip_words<const BITS: u32>(first: u64, second: u64, odd: bool) -> u64 {
    compress::<BITS>(first, odd) | compress::<BITS>(second, odd).wrapping_shl(HALF_VECTOR_BITS)
}

const fn transpose_half<const BITS: u32>(n: u64, m: u64, odd: bool) -> u64 {
    let even = stage_mask(BITS);
    if odd {
        (n.wrapping_shr(BITS) & even) | (m & even.wrapping_shl(BITS))
    } else {
        (n & even) | (m & even).wrapping_shl(BITS)
    }
}

const fn high_word(x: u64) -> u64 {
    x.wrapping_shr(HALF_VECTOR_BITS)
}

const fn permute_lanes<const BITS: u32>(kind: Permute, odd: bool, wide: bool, (n, m): (&Quad, &Quad)) -> Quad {
    let part = odd as usize;
    match kind {
        Permute::Transpose => {
            let low = transpose_half::<BITS>(n[0], m[0], odd);
            [low, if wide { transpose_half::<BITS>(n[1], m[1], odd) } else { 0 }]
        }
        Permute::Zip if wide => {
            let (a, b) = (n[part], m[part]);
            [zip_words::<BITS>(a, b), zip_words::<BITS>(high_word(a), high_word(b))]
        }
        Permute::Zip => {
            let shift = if odd { HALF_VECTOR_BITS } else { 0 };
            [zip_words::<BITS>(n[0].wrapping_shr(shift), m[0].wrapping_shr(shift)), 0]
        }
        Permute::Unzip if wide => {
            [unzip_words::<BITS>(n[0], n[1], odd), unzip_words::<BITS>(m[0], m[1], odd)]
        }
        Permute::Unzip => [unzip_words::<BITS>(n[0], m[0], odd), 0],
    }
}

#[must_use]
pub const fn permute(kind: Permute, odd: bool, size: u32, wide: bool, operands: (&Quad, &Quad)) -> Quad {
    match size {
        0 => permute_lanes::<BYTE_LANE>(kind, odd, wide, operands),
        SIZE_HALF => permute_lanes::<HALF_LANE>(kind, odd, wide, operands),
        SIZE_WORD => permute_lanes::<WORD_LANE>(kind, odd, wide, operands),
        _ => {
            let part = odd as usize;
            [operands.0[part], operands.1[part]]
        }
    }
}

const fn add(lane: Lane, a: u64, b: u64) -> u64 {
    if lane.bits == DOUBLE_WORD_BITS {
        return a.wrapping_add(b);
    }
    let high = lane.high();
    (a & !high).wrapping_add(b & !high) ^ ((a ^ b) & high)
}

const fn sub(lane: Lane, a: u64, b: u64) -> u64 {
    if lane.bits == DOUBLE_WORD_BITS {
        return a.wrapping_sub(b);
    }
    let high = lane.high();
    (a | high).wrapping_sub(b & !high) ^ ((a ^ !b) & high)
}

const fn not_zero_flags(lane: Lane, x: u64) -> u64 {
    let high = lane.high();
    ((x & !high).wrapping_add(!high) | x) & high
}

const fn less_flags(lane: Lane, x: u64, y: u64) -> u64 {
    ((!x & y) | (!(x ^ y) & sub(lane, x, y))) & lane.high()
}

const fn signed_less_flags(lane: Lane, x: u64, y: u64) -> u64 {
    let high = lane.high();
    less_flags(lane, x ^ high, y ^ high)
}

const fn compare_equal(lane: Lane, a: u64, b: u64) -> u64 {
    if lane.bits == DOUBLE_WORD_BITS {
        return if a == b { u64::MAX } else { 0 };
    }
    lane.flags_to_lanes(!not_zero_flags(lane, a ^ b) & lane.high())
}

const fn compare_test(lane: Lane, a: u64, b: u64) -> u64 {
    lane.flags_to_lanes(not_zero_flags(lane, a & b))
}

const fn greater(lane: Lane, a: u64, b: u64, signed_value: bool) -> u64 {
    lane.flags_to_lanes(if signed_value { signed_less_flags(lane, b, a) } else { less_flags(lane, b, a) })
}

const fn greater_equal(lane: Lane, a: u64, b: u64, signed_value: bool) -> u64 {
    let less = if signed_value { signed_less_flags(lane, a, b) } else { less_flags(lane, a, b) };
    lane.flags_to_lanes(!less & lane.high())
}

const fn select(mask: u64, if_set: u64, if_clear: u64) -> u64 {
    (if_set & mask) | (if_clear & !mask)
}

const fn max(lane: Lane, a: u64, b: u64, signed_value: bool) -> u64 {
    select(greater(lane, a, b, signed_value), a, b)
}

const fn min(lane: Lane, a: u64, b: u64, signed_value: bool) -> u64 {
    select(greater(lane, a, b, signed_value), b, a)
}

const fn absolute_difference(lane: Lane, a: u64, b: u64, signed_value: bool) -> u64 {
    select(greater(lane, a, b, signed_value), sub(lane, a, b), sub(lane, b, a))
}

const fn halving_add(lane: Lane, (a, b): (u64, u64), round: bool, signed_value: bool) -> u64 {
    let high = lane.high();
    let flip = if signed_value { high } else { 0 };
    let (x, y) = (a ^ flip, b ^ flip);
    let half_difference = (x ^ y).wrapping_shr(1) & !high;
    let average = if round { (x | y).wrapping_sub(half_difference) } else { (x & y).wrapping_add(half_difference) };
    average ^ flip
}

#[must_use]
pub const fn handles_same(op: Op2) -> bool {
    matches!(
        op,
        Op2::Add
            | Op2::Sub
            | Op2::CompareEqual
            | Op2::CompareTest
            | Op2::CompareGreater
            | Op2::CompareHigher
            | Op2::CompareGreaterEqual
            | Op2::CompareHigherSame
            | Op2::SignedMax
            | Op2::UnsignedMax
            | Op2::SignedMin
            | Op2::UnsignedMin
            | Op2::SignedAbsDiff
            | Op2::UnsignedAbsDiff
            | Op2::SignedAbsDiffAccumulate
            | Op2::UnsignedAbsDiffAccumulate
            | Op2::SignedHalvingAdd
            | Op2::UnsignedHalvingAdd
            | Op2::SignedRoundingHalvingAdd
            | Op2::UnsignedRoundingHalvingAdd
    )
}

const fn same_half(op: Op2, lane: Lane, (a, b, accumulator): (u64, u64, u64)) -> u64 {
    match op {
        Op2::Add => add(lane, a, b),
        Op2::Sub => sub(lane, a, b),
        Op2::CompareEqual => compare_equal(lane, a, b),
        Op2::CompareTest => compare_test(lane, a, b),
        Op2::CompareGreater => greater(lane, a, b, true),
        Op2::CompareHigher => greater(lane, a, b, false),
        Op2::CompareGreaterEqual => greater_equal(lane, a, b, true),
        Op2::CompareHigherSame => greater_equal(lane, a, b, false),
        Op2::SignedMax => max(lane, a, b, true),
        Op2::UnsignedMax => max(lane, a, b, false),
        Op2::SignedMin => min(lane, a, b, true),
        Op2::UnsignedMin => min(lane, a, b, false),
        Op2::SignedAbsDiff => absolute_difference(lane, a, b, true),
        Op2::UnsignedAbsDiff => absolute_difference(lane, a, b, false),
        Op2::SignedAbsDiffAccumulate => add(lane, accumulator, absolute_difference(lane, a, b, true)),
        Op2::UnsignedAbsDiffAccumulate => add(lane, accumulator, absolute_difference(lane, a, b, false)),
        Op2::SignedHalvingAdd => halving_add(lane, (a, b), false, true),
        Op2::UnsignedHalvingAdd => halving_add(lane, (a, b), false, false),
        Op2::SignedRoundingHalvingAdd => halving_add(lane, (a, b), true, true),
        _ => halving_add(lane, (a, b), true, false),
    }
}

#[must_use]
pub fn same_quad(op: Op2, size: u32, (n, m, accumulator): (&Quad, &Quad, &Quad), lanes: u32) -> Quad {
    let lane = Lane::of(size);
    let per_half = lane.per_half();
    let low = same_half(op, lane, (n[0], m[0], accumulator[0])) & lane.keep(lanes.min(per_half));
    let high = same_half(op, lane, (n[1], m[1], accumulator[1]));
    [low, if lanes > per_half { high } else { 0 }]
}

macro_rules! plain_quad {
    ($name:ident, $half:ident) => {
        #[inline(always)]
        #[must_use]
        pub fn $name(lane: Lane, (n, m): (&Quad, &Quad), lanes: u32) -> Quad {
            let per_half = lane.per_half();
            let low = $half(lane, n[0], m[0]) & lane.keep(lanes.min(per_half));
            let high = $half(lane, n[1], m[1]);
            [low, if lanes > per_half { high } else { 0 }]
        }
    };
}

macro_rules! shift_quad_inline {
    ($name:ident, $half:ident) => {
        #[inline(always)]
        #[must_use]
        pub fn $name(lane: Lane, n: &Quad, (amount, lanes): (u32, u32)) -> Quad {
            let per_half = lane.per_half();
            let low = $half(lane, n[0], amount) & lane.keep(lanes.min(per_half));
            let high = $half(lane, n[1], amount);
            [low, if lanes > per_half { high } else { 0 }]
        }
    };
}

shift_quad_inline!(left_quad, left_half);
shift_quad_inline!(unsigned_right_quad, unsigned_right_half);
shift_quad_inline!(signed_right_quad, signed_right_half);
plain_quad!(add_quad, add);
plain_quad!(sub_quad, sub);
plain_quad!(compare_equal_quad, compare_equal);

const fn logical_right(lane: Lane, a: u64, amount: u32) -> u64 {
    if amount >= lane.bits { 0 } else { a.wrapping_shr(amount) & lane.right_mask(amount) }
}

const fn rounding_bits(lane: Lane, a: u64, amount: u32) -> u64 {
    a.wrapping_shr(amount.wrapping_sub(1)) & lane.ones
}

const fn shift_right(lane: Lane, a: u64, amount: u32, mode: (bool, bool)) -> u64 {
    let (signed_value, round) = mode;
    let mut result = logical_right(lane, a, amount);
    if signed_value {
        let negative = a.wrapping_shr(lane.bits.wrapping_sub(1)) & lane.ones;
        let fill_from = lane.bits.wrapping_sub(if amount >= lane.bits { lane.bits } else { amount });
        result |= negative.wrapping_mul(ones(lane.bits).wrapping_shl(fill_from) & ones(lane.bits));
    }
    if round {
        result = add(lane, result, rounding_bits(lane, a, amount));
    }
    result
}

const fn shift_left_insert(lane: Lane, accumulator: u64, a: u64, amount: u32) -> u64 {
    let moved = lane.left_mask(amount);
    (accumulator & !moved) | (a.wrapping_shl(amount) & moved)
}

const fn shift_right_insert(lane: Lane, accumulator: u64, a: u64, amount: u32) -> u64 {
    let kept = if amount >= lane.bits { 0 } else { lane.right_mask(amount) };
    (accumulator & !kept) | (logical_right(lane, a, amount) & kept)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shift {
    SignedRight,
    UnsignedRight,
    SignedRightAccumulate,
    UnsignedRightAccumulate,
    SignedRoundingRight,
    UnsignedRoundingRight,
    SignedRoundingRightAccumulate,
    UnsignedRoundingRightAccumulate,
    RightInsert,
    Left,
    LeftInsert,
}

const fn left_half(lane: Lane, a: u64, amount: u32) -> u64 {
    if lane.bits == DOUBLE_WORD_BITS {
        return a.wrapping_shl(amount);
    }
    a.wrapping_shl(amount) & lane.left_mask(amount)
}

const fn unsigned_right_half(lane: Lane, a: u64, amount: u32) -> u64 {
    if lane.bits == DOUBLE_WORD_BITS {
        return if amount >= DOUBLE_WORD_BITS { 0 } else { a.wrapping_shr(amount) };
    }
    shift_right(lane, a, amount, (false, false))
}

const fn signed_right_half(lane: Lane, a: u64, amount: u32) -> u64 {
    if lane.bits == DOUBLE_WORD_BITS {
        return a.cast_signed().wrapping_shr(if amount >= DOUBLE_WORD_BITS { DOUBLE_WORD_BITS.wrapping_sub(1) } else { amount }).cast_unsigned();
    }
    shift_right(lane, a, amount, (true, false))
}

const fn shift_half(shift: Shift, lane: Lane, (a, accumulator): (u64, u64), amount: u32) -> u64 {
    match shift {
        Shift::SignedRight => signed_right_half(lane, a, amount),
        Shift::UnsignedRight => unsigned_right_half(lane, a, amount),
        Shift::SignedRightAccumulate => add(lane, accumulator, shift_right(lane, a, amount, (true, false))),
        Shift::UnsignedRightAccumulate => add(lane, accumulator, shift_right(lane, a, amount, (false, false))),
        Shift::SignedRoundingRight => shift_right(lane, a, amount, (true, true)),
        Shift::UnsignedRoundingRight => shift_right(lane, a, amount, (false, true)),
        Shift::SignedRoundingRightAccumulate => add(lane, accumulator, shift_right(lane, a, amount, (true, true))),
        Shift::UnsignedRoundingRightAccumulate => add(lane, accumulator, shift_right(lane, a, amount, (false, true))),
        Shift::RightInsert => shift_right_insert(lane, accumulator, a, amount),
        Shift::Left => left_half(lane, a, amount),
        Shift::LeftInsert => shift_left_insert(lane, accumulator, a, amount),
    }
}

#[must_use]
pub fn shift_quad(shift: Shift, size: u32, (n, accumulator): (&Quad, &Quad), (amount, lanes): (u32, u32)) -> Quad {
    let lane = Lane::of(size);
    let per_half = lane.per_half();
    let low = shift_half(shift, lane, (n[0], accumulator[0]), amount) & lane.keep(lanes.min(per_half));
    let high = shift_half(shift, lane, (n[1], accumulator[1]), amount);
    [low, if lanes > per_half { high } else { 0 }]
}

#[cfg(test)]
mod tests {
    use super::super::lanes::{ZERO, get, put};
    use super::super::samples::Samples;
    use super::*;

    const SAMPLES: u32 = 200;

    fn lane_get(quad: &Quad, size: u32, index: u32) -> u64 {
        match size {
            0 => get::<BYTE_LANE>(quad, index),
            1 => get::<HALF_LANE>(quad, index),
            2 => get::<WORD_LANE>(quad, index),
            _ => get::<64>(quad, index),
        }
    }

    fn lane_put(quad: &mut Quad, size: u32, index: u32, value: u64) {
        match size {
            0 => put::<BYTE_LANE>(quad, index, value),
            1 => put::<HALF_LANE>(quad, index, value),
            2 => put::<WORD_LANE>(quad, index, value),
            _ => put::<64>(quad, index, value),
        }
    }

    fn reference_permute(kind: Permute, part: u32, size: u32, wide: bool, (n, m): (&Quad, &Quad)) -> Quad {
        let total = 128 >> (size + 3);
        let elements = if wide { total } else { total / 2 };
        let half = elements / 2;
        let mut result = ZERO;
        for index in 0..match kind {
            Permute::Unzip => elements,
            _ => half,
        } {
            match kind {
                Permute::Unzip => {
                    let source = 2 * index + part;
                    let value = if source < elements { lane_get(n, size, source) } else { lane_get(m, size, source - elements) };
                    lane_put(&mut result, size, index, value);
                }
                Permute::Transpose => {
                    lane_put(&mut result, size, 2 * index, lane_get(n, size, 2 * index + part));
                    lane_put(&mut result, size, 2 * index + 1, lane_get(m, size, 2 * index + part));
                }
                Permute::Zip => {
                    let source = part * half + index;
                    lane_put(&mut result, size, 2 * index, lane_get(n, size, source));
                    lane_put(&mut result, size, 2 * index + 1, lane_get(m, size, source));
                }
            }
        }
        result
    }

    #[test]
    fn permutes_match_the_lane_by_lane_definition() {
        let mut samples = Samples::new();
        for _ in 0..SAMPLES {
            let (n, m) = (samples.quad(), samples.quad());
            for kind in [Permute::Unzip, Permute::Transpose, Permute::Zip] {
                for size in 0..=SIZE_MASK {
                    for part in 0..2 {
                        for wide in [false, true] {
                            if size == SIZE_MASK && !wide {
                                continue;
                            }
                            let got = permute(kind, part == 1, size, wide, (&n, &m));
                            assert_eq!(got, reference_permute(kind, part, size, wide, (&n, &m)), "{kind:?} {size} {part} {wide}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn reverses_match_the_lane_by_lane_definition() {
        let mut samples = Samples::new();
        for _ in 0..SAMPLES {
            let n = samples.quad();
            for (size, container) in [(0, 16), (0, 32), (0, 64), (1, 32), (1, 64), (2, 64)] {
                let per = container >> (size + 3);
                let mut want = ZERO;
                for index in 0..(128 >> (size + 3)) {
                    lane_put(&mut want, size, index, lane_get(&n, size, index ^ (per - 1)));
                }
                assert_eq!(reverse(size, container, &n), want, "{size} {container}");
            }
        }
    }

    const HALF_BYTES: u32 = 8;

    #[test]
    fn lane_tables_tile_sixty_four_bits_with_one_marker_per_lane() {
        for size in 0..=SIZE_MASK {
            let lane = Lane::of(size);
            assert_eq!(lane.bits, u8::BITS << size);
            assert_eq!(lane.ones.count_ones(), HALF_BYTES >> size);
            assert_eq!(lane.per_half(), HALF_BYTES >> size);
            assert_eq!(lane.high(), lane.ones << (lane.bits - 1));
        }
    }
}
