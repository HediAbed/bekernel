use std::error::Error;

use kwemu_executor::space::CODE_BASE;

use crate::asm::{Asm, UnboundLabel, add_imm, brk, mov, movz, ret, subs_imm};
use crate::scenario::{Matrix, Scenario, check_all};

const COUNTER: u32 = 28;
const OTHER_TARGET: u32 = 16;
const LINK_REGISTER: u32 = 30;
const NOT_EQUAL: u32 = 1;
const ITERATIONS: u32 = 24;
const INSTRUCTION_CAP: u64 = 2000;
const PAGE_WORDS: u64 = 1024;
const WORD_BYTES: u64 = 4;
const PADDING_WORDS: usize = 4;
const TAG_SHIFT: u32 = 56;
const TAG: u64 = 0x5a;

struct Returning {
    code: Vec<u32>,
    other_target: u64,
}

fn address_of_word(index: u32) -> u64 {
    CODE_BASE + u64::from(index) * WORD_BYTES
}

fn returns_to_a_site_and_to_a_block_that_follows_no_call() -> Result<Returning, UnboundLabel> {
    let mut asm = Asm::new();
    let (top, function, plain, other) = (asm.label(), asm.label(), asm.label(), asm.label());
    asm.emit([movz(COUNTER, ITERATIONS)]);
    asm.bind(top);
    asm.emit([add_imm(0, 0, 1)]);
    asm.bl(function);
    asm.emit([subs_imm(COUNTER, COUNTER, 1)]);
    asm.b_cond(NOT_EQUAL, top);
    asm.emit([brk()]);
    asm.pad_to_page(1);
    asm.bind(function);
    asm.emit([add_imm(1, 1, 1)]);
    asm.tbz(0, 0, plain);
    asm.emit([mov(LINK_REGISTER, OTHER_TARGET)]);
    asm.bind(plain);
    asm.emit([ret()]);
    asm.pad_to_page(2);
    asm.emit(std::iter::repeat_n(brk(), PADDING_WORDS));
    asm.bind(other);
    let other_target = address_of_word(asm.here());
    asm.emit([subs_imm(COUNTER, COUNTER, 1)]);
    asm.b_cond(NOT_EQUAL, top);
    asm.emit([brk()]);
    Ok(Returning { code: asm.finish()?, other_target })
}

fn scenario(name: &str, returning: &Returning, target: u64) -> Scenario {
    Scenario::new(name, returning.code.clone())
        .with_register(OTHER_TARGET as usize, target)
        .with_instruction_cap(INSTRUCTION_CAP)
}

#[test]
fn a_return_to_a_call_site_or_to_a_block_that_follows_no_call_ends_where_the_interpreter_ends()
-> Result<(), Box<dyn Error>> {
    let returning = returns_to_a_site_and_to_a_block_that_follows_no_call()?;
    let scenarios = [
        scenario("returns alternate between a site and a mid page block", &returning, returning.other_target),
        scenario(
            "returns alternate between a site and a tagged address",
            &returning,
            returning.other_target | TAG << TAG_SHIFT,
        ),
        scenario(
            "returns alternate between a site and an unaligned address",
            &returning,
            returning.other_target + 1,
        ),
        scenario(
            "returns alternate between a site and the page start",
            &returning,
            address_of_word(0) + PAGE_WORDS * WORD_BYTES,
        ),
    ];
    let activity = check_all(&scenarios, &Matrix::every_budget())?;
    assert!(activity.members > 0, "no region was formed: {activity:?}");
    Ok(())
}
