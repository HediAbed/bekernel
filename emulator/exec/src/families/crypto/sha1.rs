use crate::shared::quad_lanes::{from_words, words};

const ROUNDS: usize = 4;
const HASH_ROTATE: u32 = 5;
const STATE_ROTATE: u32 = 30;
const SCHEDULE_ROTATE: u32 = 1;
const TOP_ROTATE: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Function {
    Choose,
    Parity,
    Majority,
}

const fn choose(x: u32, y: u32, z: u32) -> u32 {
    ((y ^ z) & x) ^ z
}

const fn majority(x: u32, y: u32, z: u32) -> u32 {
    (x & y) | ((x | y) & z)
}

const fn boolean(function: Function, x: u32, y: u32, z: u32) -> u32 {
    match function {
        Function::Choose => choose(x, y, z),
        Function::Parity => x ^ y ^ z,
        Function::Majority => majority(x, y, z),
    }
}

#[must_use]
pub fn hash(function: Function, state: u128, extra: u32, schedule: u128) -> u128 {
    let mut lanes = words(state);
    let mut carried = extra;
    let message = words(schedule);
    let mut round = 0;
    while round < ROUNDS {
        let [head, left, middle, tail] = lanes;
        let sum = carried
            .wrapping_add(head.rotate_left(HASH_ROTATE))
            .wrapping_add(boolean(function, left, middle, tail))
            .wrapping_add(message[round]);
        lanes = [sum, head, left.rotate_left(STATE_ROTATE), middle];
        carried = tail;
        round = round.wrapping_add(1);
    }
    from_words(lanes)
}

#[must_use]
pub fn schedule_part0(destination: u128, source: u128, message: u128) -> u128 {
    let [_, _, a2, a3] = words(destination);
    let [b0, b1, _, _] = words(source);
    from_words([a2, a3, b0, b1]) ^ destination ^ message
}

#[must_use]
pub fn schedule_part1(destination: u128, source: u128) -> u128 {
    let [a0, a1, a2, a3] = words(destination);
    let [_, b1, b2, b3] = words(source);
    let t0 = a0 ^ b1;
    let t1 = a1 ^ b2;
    let t2 = a2 ^ b3;
    from_words([
        t0.rotate_left(SCHEDULE_ROTATE),
        t1.rotate_left(SCHEDULE_ROTATE),
        t2.rotate_left(SCHEDULE_ROTATE),
        a3.rotate_left(SCHEDULE_ROTATE) ^ t0.rotate_left(TOP_ROTATE),
    ])
}

#[must_use]
pub const fn fixed_rotate(value: u32) -> u32 {
    value.rotate_left(STATE_ROTATE)
}
