use crate::shared::quad_lanes::{from_words, words};

const ROUNDS: usize = 4;
const BIG_SIGMA0_FIRST: u32 = 2;
const BIG_SIGMA0_SECOND: u32 = 13;
const BIG_SIGMA0_THIRD: u32 = 22;
const BIG_SIGMA1_FIRST: u32 = 6;
const BIG_SIGMA1_SECOND: u32 = 11;
const BIG_SIGMA1_THIRD: u32 = 25;
const SMALL_SIGMA0_FIRST: u32 = 7;
const SMALL_SIGMA0_SECOND: u32 = 18;
const SMALL_SIGMA0_SHIFT: u32 = 3;
const SMALL_SIGMA1_FIRST: u32 = 17;
const SMALL_SIGMA1_SECOND: u32 = 19;
const SMALL_SIGMA1_SHIFT: u32 = 10;

const fn choose(x: u32, y: u32, z: u32) -> u32 {
    ((y ^ z) & x) ^ z
}

const fn majority(x: u32, y: u32, z: u32) -> u32 {
    (x & y) | ((x | y) & z)
}

const fn big_sigma0(x: u32) -> u32 {
    x.rotate_right(BIG_SIGMA0_FIRST) ^ x.rotate_right(BIG_SIGMA0_SECOND) ^ x.rotate_right(BIG_SIGMA0_THIRD)
}

const fn big_sigma1(x: u32) -> u32 {
    x.rotate_right(BIG_SIGMA1_FIRST) ^ x.rotate_right(BIG_SIGMA1_SECOND) ^ x.rotate_right(BIG_SIGMA1_THIRD)
}

const fn small_sigma0(x: u32) -> u32 {
    x.rotate_right(SMALL_SIGMA0_FIRST) ^ x.rotate_right(SMALL_SIGMA0_SECOND) ^ x.wrapping_shr(SMALL_SIGMA0_SHIFT)
}

const fn small_sigma1(x: u32) -> u32 {
    x.rotate_right(SMALL_SIGMA1_FIRST) ^ x.rotate_right(SMALL_SIGMA1_SECOND) ^ x.wrapping_shr(SMALL_SIGMA1_SHIFT)
}

#[must_use]
pub fn hash(first: u128, second: u128, schedule: u128, first_part: bool) -> u128 {
    let mut x = words(first);
    let mut y = words(second);
    let w = words(schedule);
    let mut round = 0;
    while round < ROUNDS {
        let [xa, xb, xc, xd] = x;
        let [ya, yb, yc, yd] = y;
        let t1 = yd
            .wrapping_add(big_sigma1(ya))
            .wrapping_add(choose(ya, yb, yc))
            .wrapping_add(w[round]);
        let x_next_tail = xd.wrapping_add(t1);
        let y_next_head = t1.wrapping_add(big_sigma0(xa)).wrapping_add(majority(xa, xb, xc));
        x = [y_next_head, xa, xb, xc];
        y = [x_next_tail, ya, yb, yc];
        round = round.wrapping_add(1);
    }
    from_words(if first_part { x } else { y })
}

#[must_use]
pub fn schedule_part0(destination: u128, source: u128) -> u128 {
    let [a0, a1, a2, a3] = words(destination);
    let [b0, ..] = words(source);
    from_words([
        small_sigma0(a1).wrapping_add(a0),
        small_sigma0(a2).wrapping_add(a1),
        small_sigma0(a3).wrapping_add(a2),
        small_sigma0(b0).wrapping_add(a3),
    ])
}

#[must_use]
pub fn schedule_part1(destination: u128, source: u128, message: u128) -> u128 {
    let [a0, a1, a2, a3] = words(destination);
    let [_, b1, b2, b3] = words(source);
    let [m0, _, m2, m3] = words(message);
    let r0 = small_sigma1(m2).wrapping_add(a0).wrapping_add(b1);
    let r1 = small_sigma1(m3).wrapping_add(a1).wrapping_add(b2);
    let r2 = small_sigma1(r0).wrapping_add(a2).wrapping_add(b3);
    let r3 = small_sigma1(r1).wrapping_add(a3).wrapping_add(m0);
    from_words([r0, r1, r2, r3])
}
