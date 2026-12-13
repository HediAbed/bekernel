use kwemu_state::field::{Field, rd, rm, rn};
use kwemu_state::{Exit, Feature};

use super::{set_vector, sha1, sha256, vector};
use crate::context::Context;
use crate::memory::Memory;
use crate::shared::quad_lanes::words;

const SIZE: Field = Field::new(23, 22);
const THREE_OPCODE: Field = Field::new(14, 12);
const TWO_OPCODE: Field = Field::new(16, 12);
const THREE_SHA1_LIMIT: u32 = 4;
const THREE_SHA1_CHOOSE: u32 = 0;
const THREE_SHA1_PARITY: u32 = 1;
const THREE_SHA1_MAJORITY: u32 = 2;
const THREE_SHA1_SCHEDULE0: u32 = 3;
const THREE_SHA256_HASH: u32 = 4;
const THREE_SHA256_HASH2: u32 = 5;
const THREE_SHA256_SCHEDULE1: u32 = 6;
const THREE_RESERVED: u32 = 7;
const TWO_SHA1_FIXED_ROTATE: u32 = 0;
const TWO_SHA1_SCHEDULE1: u32 = 1;
const TWO_SHA256_SCHEDULE0: u32 = 2;

fn low_lane(value: u128) -> u32 {
    let [first, ..] = words(value);
    first
}

fn three_feature(opcode: u32) -> Feature {
    if opcode < THREE_SHA1_LIMIT { Feature::Sha1 } else { Feature::Sha2 }
}

pub fn three<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if SIZE.get(word) != 0 {
        return cx.illegal(word);
    }
    let opcode = THREE_OPCODE.get(word);
    if !cx.isa().has(three_feature(opcode)) || opcode == THREE_RESERVED {
        return cx.illegal(word);
    }
    let destination = rd(word);
    let current = vector(cx.regs, destination);
    let first = vector(cx.regs, rn(word));
    let second = vector(cx.regs, rm(word));
    let result = match opcode {
        THREE_SHA1_CHOOSE => sha1::hash(sha1::Function::Choose, current, low_lane(first), second),
        THREE_SHA1_PARITY => sha1::hash(sha1::Function::Parity, current, low_lane(first), second),
        THREE_SHA1_MAJORITY => sha1::hash(sha1::Function::Majority, current, low_lane(first), second),
        THREE_SHA1_SCHEDULE0 => sha1::schedule_part0(current, first, second),
        THREE_SHA256_HASH => sha256::hash(current, first, second, true),
        THREE_SHA256_HASH2 => sha256::hash(first, current, second, false),
        THREE_SHA256_SCHEDULE1 => sha256::schedule_part1(current, first, second),
        _ => return cx.illegal(word),
    };
    set_vector(cx.regs, destination, result);
    Exit::Next
}

pub fn two<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if SIZE.get(word) != 0 {
        return cx.illegal(word);
    }
    let destination = rd(word);
    let source = vector(cx.regs, rn(word));
    let current = vector(cx.regs, destination);
    let result = match TWO_OPCODE.get(word) {
        TWO_SHA1_FIXED_ROTATE if cx.isa().has(Feature::Sha1) => u128::from(sha1::fixed_rotate(low_lane(source))),
        TWO_SHA1_SCHEDULE1 if cx.isa().has(Feature::Sha1) => sha1::schedule_part1(current, source),
        TWO_SHA256_SCHEDULE0 if cx.isa().has(Feature::Sha2) => sha256::schedule_part0(current, source),
        _ => return cx.illegal(word),
    };
    set_vector(cx.regs, destination, result);
    Exit::Next
}
