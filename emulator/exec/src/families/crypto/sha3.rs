use kwemu_state::field::{Field, ra, rd, rm, rn};
use kwemu_state::{Exit, Feature};

use super::{set_vector, vector};
use crate::context::Context;
use crate::memory::Memory;
use crate::shared::quad_lanes::{from_halves, halves};

const OP0: Field = Field::new(22, 21);
const ROTATION: Field = Field::new(15, 10);
const OP0_EOR3: u32 = 0;
const OP0_LIMIT: u32 = 2;
const RAX1_ROTATE: u32 = 1;

#[must_use]
pub const fn eor3(first: u128, second: u128, third: u128) -> u128 {
    first ^ second ^ third
}

#[must_use]
pub const fn bcax(first: u128, second: u128, third: u128) -> u128 {
    first ^ (second & !third)
}

#[must_use]
pub fn rax1(first: u128, second: u128) -> u128 {
    let [x0, x1] = halves(first);
    let [y0, y1] = halves(second);
    from_halves([x0 ^ y0.rotate_left(RAX1_ROTATE), x1 ^ y1.rotate_left(RAX1_ROTATE)])
}

#[must_use]
pub fn xar(first: u128, second: u128, rotation: u32) -> u128 {
    let [x0, x1] = halves(first);
    let [y0, y1] = halves(second);
    from_halves([(x0 ^ y0).rotate_right(rotation), (x1 ^ y1).rotate_right(rotation)])
}

pub fn four_register<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    let operation = OP0.get(word);
    if operation >= OP0_LIMIT || !cx.isa().has(Feature::Sha3) {
        return cx.illegal(word);
    }
    let first = vector(cx.regs, rn(word));
    let second = vector(cx.regs, rm(word));
    let third = vector(cx.regs, ra(word));
    let result = if operation == OP0_EOR3 { eor3(first, second, third) } else { bcax(first, second, third) };
    set_vector(cx.regs, rd(word), result);
    Exit::Next
}

pub fn xar_instruction<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    if !cx.isa().has(Feature::Sha3) {
        return cx.illegal(word);
    }
    let result = xar(vector(cx.regs, rn(word)), vector(cx.regs, rm(word)), ROTATION.get(word));
    set_vector(cx.regs, rd(word), result);
    Exit::Next
}
