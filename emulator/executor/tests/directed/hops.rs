use std::error::Error;

use kwemu_executor::drive::Activity;
use kwemu_executor::encode::system::NOP;
use kwemu_executor::space::{PageKind, data_page};
use kwemu_state::layout::values::MAX_BLOCK;

use crate::asm::{Asm, UnboundLabel, add_imm, brk, cmp_imm, ic_ivau, movz, ret, str, sub_imm, subs_imm};
use crate::scenario::{Matrix, Scenario, check_all};

const COUNTER: u32 = 28;
const PATCH_WORD: u32 = 27;
const CODE_ALIAS_BASE: u32 = 19;
const EQUAL: u32 = 0;
const NOT_EQUAL: u32 = 1;
const LESS_THAN: u32 = 11;
const ITERATIONS: u32 = 60;
const LONG_ITERATIONS: u32 = 400;
const SWITCH_AT: u32 = 30;
const LOOP_INSTRUCTION_CAP: u64 = 4000;
const CODE_ALIAS_PAGE: usize = 3;
const WORD_BYTES: u32 = 4;
const PATCHED_ADDEND: u32 = 2;
const ONE_RUN_ENTRY_LIMIT: u64 = 12;
const RUNS_PER_UNBOUNDED_CHECK: u64 = 2;
const INTERRUPT_EVERY: [usize; 2] = [1, 3];

#[derive(Clone, Copy, Debug)]
enum Test {
    ZeroBit,
    SetBit,
    Compare,
    CompareZero,
}

const TESTS: [Test; 4] = [Test::ZeroBit, Test::SetBit, Test::Compare, Test::CompareZero];
const ENDINGS: [Ending; 2] = [Ending::SideExit, Ending::Terminator];

#[derive(Clone, Copy, Debug)]
enum Ending {
    SideExit,
    Terminator,
}

fn nops_before_the_last_instruction(ending: Ending, leading: usize) -> usize {
    match ending {
        Ending::SideExit => 0,
        Ending::Terminator => MAX_BLOCK - 1 - leading,
    }
}

fn diamond(test: Test, ending: Ending, iterations: u32) -> Result<Vec<u32>, UnboundLabel> {
    let mut asm = Asm::new();
    let (even, join, top) = (asm.label(), asm.label(), asm.label());
    asm.emit([movz(COUNTER, iterations)]);
    asm.bind(top);
    asm.emit([add_imm(0, 0, 1)]);
    match test {
        Test::Compare => asm.emit([cmp_imm(true, 0, SWITCH_AT)]),
        Test::CompareZero => asm.emit([sub_imm(4, 0, SWITCH_AT)]),
        Test::ZeroBit | Test::SetBit => &mut asm,
    };
    let leading = match test {
        Test::Compare | Test::CompareZero => 2,
        Test::ZeroBit | Test::SetBit => 1,
    };
    asm.emit(std::iter::repeat_n(NOP, nops_before_the_last_instruction(ending, leading)));
    match test {
        Test::ZeroBit => asm.tbz(0, 0, even),
        Test::SetBit => asm.tbnz(0, 0, even),
        Test::Compare => asm.b_cond(LESS_THAN, even),
        Test::CompareZero => asm.cbz(4, even),
    };
    asm.emit([add_imm(1, 1, 1)]);
    asm.b(join);
    asm.bind(even);
    asm.emit([add_imm(2, 2, 1)]);
    asm.bind(join);
    asm.emit([subs_imm(COUNTER, COUNTER, 1)]);
    asm.b_cond(NOT_EQUAL, top);
    asm.emit([brk()]);
    asm.finish()
}

fn terminating_diamond(set_bit: bool, iterations: u32) -> Result<Vec<u32>, UnboundLabel> {
    let mut asm = Asm::new();
    let (top, even, back, done) = (asm.label(), asm.label(), asm.label(), asm.label());
    asm.emit([movz(COUNTER, iterations)]);
    asm.bind(top);
    asm.emit([add_imm(0, 0, 1), sub_imm(COUNTER, COUNTER, 1)]);
    asm.cbz(COUNTER, done);
    asm.emit(std::iter::repeat_n(NOP, nops_before_the_last_instruction(Ending::Terminator, 3)));
    if set_bit {
        asm.tbnz(0, 0, even);
    } else {
        asm.tbz(0, 0, even);
    }
    asm.emit([add_imm(1, 1, 1)]);
    asm.b(back);
    asm.bind(done);
    asm.emit([brk()]);
    asm.pad_to_page(1);
    asm.bind(back);
    asm.b(top);
    asm.pad_to_page(2);
    asm.bind(even);
    asm.emit([add_imm(2, 2, 1)]);
    asm.b(back);
    asm.finish()
}

fn call_and_return(iterations: u32) -> Result<Vec<u32>, UnboundLabel> {
    let mut asm = Asm::new();
    let (function, top) = (asm.label(), asm.label());
    asm.emit([movz(COUNTER, iterations)]);
    asm.bind(top);
    asm.emit([add_imm(0, 0, 1)]);
    asm.bl(function);
    asm.emit([subs_imm(COUNTER, COUNTER, 1)]);
    asm.b_cond(NOT_EQUAL, top);
    asm.emit([brk()]);
    asm.bind(function);
    asm.emit([add_imm(1, 1, 1), ret()]);
    asm.finish()
}

fn exit_beyond_the_region(
    iterations: u32,
    ending: Ending,
    next_page: bool,
) -> Result<Vec<u32>, UnboundLabel> {
    let mut asm = Asm::new();
    let (out, top) = (asm.label(), asm.label());
    asm.emit([movz(COUNTER, iterations)]);
    asm.bind(top);
    asm.emit([subs_imm(COUNTER, COUNTER, 1)]);
    asm.emit(std::iter::repeat_n(NOP, nops_before_the_last_instruction(ending, 1)));
    asm.b_cond(EQUAL, out);
    asm.emit([add_imm(0, 0, 1)]);
    asm.b(top);
    if next_page {
        asm.pad_to_page(1);
    }
    asm.bind(out);
    asm.emit([add_imm(3, 3, 1), brk()]);
    asm.finish()
}

fn patching_a_target(iterations: u32) -> Result<(Vec<u32>, u32), UnboundLabel> {
    let mut asm = Asm::new();
    let (even, join, top, patch, out) = (asm.label(), asm.label(), asm.label(), asm.label(), asm.label());
    asm.emit([movz(COUNTER, iterations)]);
    asm.bind(top);
    asm.emit([add_imm(0, 0, 1)]);
    asm.tbz(0, 0, even);
    asm.emit([add_imm(1, 1, 1)]);
    asm.b(join);
    let even_at = asm.here();
    asm.bind(even);
    asm.emit([add_imm(2, 2, 1), NOP]);
    asm.bind(join);
    asm.emit([subs_imm(COUNTER, COUNTER, 1)]);
    asm.b_cond(EQUAL, out);
    asm.emit([cmp_imm(true, COUNTER, iterations - SWITCH_AT)]);
    asm.b_cond(EQUAL, patch);
    asm.b(top);
    asm.bind(patch);
    asm.emit([str(PATCH_WORD, CODE_ALIAS_BASE, even_at * WORD_BYTES), ic_ivau(CODE_ALIAS_BASE)]);
    asm.b(top);
    asm.bind(out);
    asm.emit([brk()]);
    Ok((asm.finish()?, add_imm(2, 2, PATCHED_ADDEND)))
}

fn assert_hops(activity: &Activity) {
    assert!(activity.members > 0, "no region was formed: {activity:?}");
    assert!(activity.direct_hops > 0, "no forward hop was emitted: {activity:?}");
    assert!(activity.dispatched_hops > 0, "no hop through the dispatch loop was emitted: {activity:?}");
}

fn diamonds(iterations: u32) -> Result<Vec<Scenario>, UnboundLabel> {
    let mut scenarios = Vec::new();
    for test in TESTS {
        for ending in ENDINGS {
            let name = format!("diamond on {test:?} ending in a {ending:?}");
            scenarios.push(Scenario::new(name, diamond(test, ending, iterations)?));
        }
    }
    Ok(scenarios)
}

#[test]
fn a_loop_whose_branches_all_stay_in_the_region_stops_at_every_member_boundary_like_the_interpreter()
-> Result<(), Box<dyn Error>> {
    let mut scenarios = diamonds(ITERATIONS)?;
    scenarios.push(Scenario::new("call and return", call_and_return(ITERATIONS)?));
    let activity = check_all(&scenarios, &Matrix::every_budget())?;
    assert_hops(&activity);
    Ok(())
}

#[test]
fn a_loop_whose_blocks_become_hot_at_different_times_agrees_for_the_sampled_budgets()
-> Result<(), Box<dyn Error>> {
    let activity = check_all(&diamonds(LONG_ITERATIONS)?, &Matrix::sampled())?;
    assert_hops(&activity);
    Ok(())
}

#[test]
fn a_conditional_terminator_between_two_members_agrees_for_every_budget() -> Result<(), Box<dyn Error>> {
    let scenarios = [
        Scenario::new("terminating diamond on a clear bit", terminating_diamond(false, ITERATIONS)?),
        Scenario::new("terminating diamond on a set bit", terminating_diamond(true, ITERATIONS)?),
    ];
    let activity = check_all(&scenarios, &Matrix::every_budget())?;
    assert_hops(&activity);
    let activity = check_all(&scenarios, &Matrix::sampled())?;
    assert_hops(&activity);
    Ok(())
}

#[test]
fn a_hot_loop_stays_inside_its_module_for_all_its_iterations() -> Result<(), Box<dyn Error>> {
    let mut scenarios = diamonds(LONG_ITERATIONS)?;
    scenarios.push(Scenario::new("call and return", call_and_return(LONG_ITERATIONS)?));
    let mut total = Activity::default();
    for scenario in scenarios {
        let name = scenario.name.clone();
        let scenario = scenario.with_instruction_cap(LOOP_INSTRUCTION_CAP);
        let activity = check_all(&[scenario], &Matrix::unbounded())?;
        let per_run = activity.entries / RUNS_PER_UNBOUNDED_CHECK;
        assert!(per_run <= ONE_RUN_ENTRY_LIMIT, "{name} entered a module {per_run} times: {activity:?}");
        total.add(activity);
    }
    assert_hops(&total);
    Ok(())
}

#[test]
fn a_branch_to_a_target_outside_the_region_leaves_like_the_interpreter() -> Result<(), Box<dyn Error>> {
    let mut scenarios = Vec::new();
    for ending in ENDINGS {
        for next_page in [false, true] {
            let name = format!("exit on the next page {next_page} ending in a {ending:?}");
            scenarios.push(Scenario::new(name, exit_beyond_the_region(ITERATIONS, ending, next_page)?));
        }
    }
    let activity = check_all(&scenarios, &Matrix::every_budget())?;
    assert!(activity.entries > 0, "no module was entered: {activity:?}");
    Ok(())
}

#[test]
fn a_target_of_a_direct_jump_that_is_rewritten_in_the_loop_is_decoded_again() -> Result<(), Box<dyn Error>> {
    let (code, patched) = patching_a_target(ITERATIONS)?;
    let patch = (u64::from(NOP) << u32::BITS) | u64::from(patched);
    let scenario = Scenario::new("patched member", code)
        .with_register(CODE_ALIAS_BASE as usize, data_page(CODE_ALIAS_PAGE))
        .with_register(PATCH_WORD as usize, patch)
        .with_page(CODE_ALIAS_PAGE, PageKind::CodeAlias);
    let activity = check_all(&[scenario], &Matrix::every_budget())?;
    assert_hops(&activity);
    Ok(())
}

#[test]
fn an_interrupt_that_arrives_while_the_loop_runs_in_a_module_stops_it_at_the_same_instruction()
-> Result<(), Box<dyn Error>> {
    let mut scenarios = Vec::new();
    for every in INTERRUPT_EVERY {
        for scenario in diamonds(LONG_ITERATIONS)? {
            let name = format!("{}, interrupt every {every}", scenario.name);
            scenarios.push(
                Scenario { name, ..scenario }
                    .with_instruction_cap(LOOP_INSTRUCTION_CAP)
                    .with_interrupt_every(every),
            );
        }
    }
    let activity = check_all(&scenarios, &Matrix::coarse())?;
    assert_hops(&activity);
    Ok(())
}
