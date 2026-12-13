use kwemu_state::field::{DOUBLE_WORD_BITS, ones};

use super::lanes::Quad;

#[derive(Clone, Copy, Debug)]
pub struct Halves {
    pub n: u64,
    pub m: u64,
    pub accumulator: u64,
}

pub trait LaneFn {
    fn lane<const BITS: u32>(&mut self, a: u64, b: u64, accumulator: u64) -> u64;
}

pub trait HalfFn {
    fn half<const BITS: u32>(&mut self, operands: Halves, count: u32) -> u64;
}

#[derive(Debug)]
pub struct PerLane<L>(pub L);

impl<L: LaneFn> HalfFn for PerLane<L> {
    #[expect(clippy::inline_always)]
    #[inline(always)]
    fn half<const BITS: u32>(&mut self, operands: Halves, count: u32) -> u64 {
        let mask = ones(BITS);
        let Halves { n: mut a, m: mut b, accumulator: mut c } = operands;
        if BITS == DOUBLE_WORD_BITS {
            return self.0.lane::<BITS>(a, b, c);
        }
        let mut result = 0_u64;
        let mut shift = 0_u32;
        let mut index = 0_u32;
        while index < count {
            let lane = self.0.lane::<BITS>(a & mask, b & mask, c & mask) & mask;
            result |= lane.wrapping_shl(shift);
            a = a.wrapping_shr(BITS);
            b = b.wrapping_shr(BITS);
            c = c.wrapping_shr(BITS);
            shift = shift.wrapping_add(BITS);
            index = index.wrapping_add(1);
        }
        result
    }
}

const HALF_MASK: usize = 1;

#[expect(clippy::inline_always)]
#[inline(always)]
pub fn map_quad<const BITS: u32, H: HalfFn>(
    function: &mut H,
    (n, m, accumulator): (&Quad, &Quad, &Quad),
    lanes: u32,
) -> Quad {
    let per_half = DOUBLE_WORD_BITS / BITS;
    let mut result: Quad = [0, 0];
    let mut remaining = lanes;
    let mut index = 0_usize;
    while remaining > 0 {
        let at = index & HALF_MASK;
        let operands = Halves { n: n[at], m: m[at], accumulator: accumulator[at] };
        result[at] = function.half::<BITS>(operands, remaining.min(per_half));
        remaining = remaining.saturating_sub(per_half);
        index = index.wrapping_add(1);
    }
    result
}

pub trait LongFn {
    fn lane<const BITS: u32, const WIDE: u32>(&mut self, narrow: (u64, u64), wide: (u64, u64)) -> u64;
}

#[derive(Clone, Copy, Debug)]
pub struct LongHalf {
    pub narrow_n: u64,
    pub narrow_m: u64,
    pub wide_n: u64,
    pub accumulator: u64,
}

#[expect(clippy::inline_always)]
#[inline(always)]
fn long_half<const BITS: u32, const WIDE: u32, F: LongFn>(function: &mut F, operands: LongHalf, count: u32) -> u64 {
    let (narrow_mask, wide_mask) = (ones(BITS), ones(WIDE));
    let LongHalf { narrow_n: mut a, narrow_m: mut b, wide_n: mut x, accumulator: mut c } = operands;
    let mut result = 0_u64;
    let mut shift = 0_u32;
    let mut index = 0_u32;
    while index < count {
        let lane = function.lane::<BITS, WIDE>((a & narrow_mask, b & narrow_mask), (x & wide_mask, c & wide_mask));
        result |= (lane & wide_mask).wrapping_shl(shift);
        a = a.wrapping_shr(BITS);
        b = b.wrapping_shr(BITS);
        x = x.wrapping_shr(WIDE);
        c = c.wrapping_shr(WIDE);
        shift = shift.wrapping_add(WIDE);
        index = index.wrapping_add(1);
    }
    result
}

#[expect(clippy::inline_always)]
#[inline(always)]
fn long_half_all<const BITS: u32, const WIDE: u32, F: LongFn>(function: &mut F, operands: LongHalf) -> u64 {
    long_half::<BITS, WIDE, F>(function, operands, DOUBLE_WORD_BITS / WIDE)
}

#[expect(clippy::inline_always)]
#[inline(always)]
pub fn long_quad_pure<const BITS: u32, const WIDE: u32, F: LongFn>(
    function: &mut F,
    (narrow_n, narrow_m): (u64, u64),
    (n, accumulator): (&Quad, &Quad),
    lanes: u32,
) -> Quad {
    let per_half = DOUBLE_WORD_BITS / WIDE;
    let consumed = per_half.wrapping_mul(BITS);
    let low = long_half_all::<BITS, WIDE, F>(
        function,
        LongHalf { narrow_n, narrow_m, wide_n: n[0], accumulator: accumulator[0] },
    ) & ones(lanes.min(per_half).wrapping_mul(WIDE));
    let high = long_half_all::<BITS, WIDE, F>(
        function,
        LongHalf {
            narrow_n: narrow_n.wrapping_shr(consumed),
            narrow_m: narrow_m.wrapping_shr(consumed),
            wide_n: n[1],
            accumulator: accumulator[1],
        },
    );
    [low, if lanes > per_half { high } else { 0 }]
}

#[expect(clippy::inline_always)]
#[inline(always)]
pub fn long_quad<const BITS: u32, const WIDE: u32, F: LongFn>(
    function: &mut F,
    (narrow_n, narrow_m): (u64, u64),
    (n, accumulator): (&Quad, &Quad),
    lanes: u32,
) -> Quad {
    let per_half = DOUBLE_WORD_BITS / WIDE;
    let consumed = per_half.wrapping_mul(BITS);
    let low = long_half::<BITS, WIDE, F>(
        function,
        LongHalf { narrow_n, narrow_m, wide_n: n[0], accumulator: accumulator[0] },
        lanes.min(per_half),
    );
    let high = if lanes > per_half {
        long_half::<BITS, WIDE, F>(
            function,
            LongHalf {
                narrow_n: narrow_n.wrapping_shr(consumed),
                narrow_m: narrow_m.wrapping_shr(consumed),
                wide_n: n[1],
                accumulator: accumulator[1],
            },
            lanes.wrapping_sub(per_half),
        )
    } else {
        0
    };
    [low, high]
}
