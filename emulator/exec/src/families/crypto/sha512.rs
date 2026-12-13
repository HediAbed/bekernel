use kwemu_state::field::{Bit, Field, rd, rm, rn};
use kwemu_state::{Exit, Feature};

use super::{set_vector, vector};
use crate::context::Context;
use crate::memory::Memory;
use crate::shared::quad_lanes::{from_halves, halves};

const OPERATION: Field = Field::new(11, 10);
const RESERVED: Bit = Bit::new(14);
const OPERATION_H: u32 = 0;
const OPERATION_H2: u32 = 1;
const OPERATION_SU1: u32 = 2;
const OPERATION_RAX1: u32 = 3;
const BIG_SIGMA0_FIRST: u32 = 28;
const BIG_SIGMA0_SECOND: u32 = 34;
const BIG_SIGMA0_THIRD: u32 = 39;
const BIG_SIGMA1_FIRST: u32 = 14;
const BIG_SIGMA1_SECOND: u32 = 18;
const BIG_SIGMA1_THIRD: u32 = 41;
const SMALL_SIGMA0_FIRST: u32 = 1;
const SMALL_SIGMA0_SECOND: u32 = 8;
const SMALL_SIGMA0_SHIFT: u32 = 7;
const SMALL_SIGMA1_FIRST: u32 = 19;
const SMALL_SIGMA1_SECOND: u32 = 61;
const SMALL_SIGMA1_SHIFT: u32 = 6;

const fn big_sigma0(x: u64) -> u64 {
    x.rotate_right(BIG_SIGMA0_FIRST) ^ x.rotate_right(BIG_SIGMA0_SECOND) ^ x.rotate_right(BIG_SIGMA0_THIRD)
}

const fn big_sigma1(x: u64) -> u64 {
    x.rotate_right(BIG_SIGMA1_FIRST) ^ x.rotate_right(BIG_SIGMA1_SECOND) ^ x.rotate_right(BIG_SIGMA1_THIRD)
}

const fn small_sigma0(x: u64) -> u64 {
    x.rotate_right(SMALL_SIGMA0_FIRST) ^ x.rotate_right(SMALL_SIGMA0_SECOND) ^ x.wrapping_shr(SMALL_SIGMA0_SHIFT)
}

const fn small_sigma1(x: u64) -> u64 {
    x.rotate_right(SMALL_SIGMA1_FIRST) ^ x.rotate_right(SMALL_SIGMA1_SECOND) ^ x.wrapping_shr(SMALL_SIGMA1_SHIFT)
}

const fn choose(x: u64, y: u64, z: u64) -> u64 {
    (x & y) ^ (!x & z)
}

const fn majority(x: u64, y: u64, z: u64) -> u64 {
    (x & y) ^ (x & z) ^ (y & z)
}

#[must_use]
pub fn hash_part1(destination: u128, first: u128, second: u128) -> u128 {
    let [w0, w1] = halves(destination);
    let [x0, x1] = halves(first);
    let [y0, y1] = halves(second);
    let high = choose(y1, x0, x1).wrapping_add(big_sigma1(y1)).wrapping_add(w1);
    let temporary = high.wrapping_add(y0);
    let low = choose(temporary, y1, x0).wrapping_add(big_sigma1(temporary)).wrapping_add(w0);
    from_halves([low, high])
}

#[must_use]
pub fn hash_part2(destination: u128, first: u128, second: u128) -> u128 {
    let [w0, w1] = halves(destination);
    let [x0, _] = halves(first);
    let [y0, y1] = halves(second);
    let high = majority(x0, y1, y0).wrapping_add(big_sigma0(y0)).wrapping_add(w1);
    let low = majority(high, y0, y1).wrapping_add(big_sigma0(high)).wrapping_add(w0);
    from_halves([low, high])
}

#[must_use]
pub fn schedule_part0(destination: u128, source: u128) -> u128 {
    let [w0, w1] = halves(destination);
    let [x0, _] = halves(source);
    from_halves([w0.wrapping_add(small_sigma0(w1)), w1.wrapping_add(small_sigma0(x0))])
}

#[must_use]
pub fn schedule_part1(destination: u128, first: u128, second: u128) -> u128 {
    let [w0, w1] = halves(destination);
    let [x0, x1] = halves(first);
    let [y0, y1] = halves(second);
    from_halves([
        w0.wrapping_add(small_sigma1(x0)).wrapping_add(y0),
        w1.wrapping_add(small_sigma1(x1)).wrapping_add(y1),
    ])
}

fn required_feature(operation: u32) -> Feature {
    if operation == OPERATION_RAX1 { Feature::Sha3 } else { Feature::Sha512 }
}

pub fn three_register<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let operation = OPERATION.get(word);
    if RESERVED.is_set(word) || !cx.isa().has(required_feature(operation)) {
        return cx.illegal(word);
    }
    let destination = rd(word);
    let current = vector(cx.regs, destination);
    let first = vector(cx.regs, rn(word));
    let second = vector(cx.regs, rm(word));
    let result = match operation {
        OPERATION_H => hash_part1(current, first, second),
        OPERATION_H2 => hash_part2(current, first, second),
        OPERATION_SU1 => schedule_part1(current, first, second),
        OPERATION_RAX1 => super::sha3::rax1(first, second),
        _ => return cx.illegal(word),
    };
    set_vector(cx.regs, destination, result);
    Exit::Next
}

pub fn two_register<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if OPERATION.get(word) != 0 || !cx.isa().has(Feature::Sha512) {
        return cx.illegal(word);
    }
    let destination = rd(word);
    let result = schedule_part0(vector(cx.regs, destination), vector(cx.regs, rn(word)));
    set_vector(cx.regs, destination, result);
    Exit::Next
}
