use std::error::Error;

use kwemu_executor::drive::Activity;
use kwemu_executor::space::IRQ_VA;

use crate::asm::{Asm, Label, UnboundLabel, add_imm, brk, movz, ret, str, subs_imm};
use crate::scenario::{CAPS, Matrix, Scenario, UNBOUNDED, check_all, check_with};

const COUNTER: u32 = 28;
const NOT_EQUAL: u32 = 1;
const ITERATIONS: u32 = 40;
const INNER_ITERATIONS: u32 = 6;
const INNER_COUNTER: u32 = 27;
const LINK_SPINS: u32 = 2;
const RING_LINKS: [usize; 3] = [4, 20, 33];
const CALLS: [usize; 2] = [3, 12];
const INSTRUCTION_CAP: u64 = 4000;
const INTERRUPT_EVERY: [usize; 2] = [1, 3];
const IRQ_ADDRESS: u32 = 26;
const IRQ_VALUE: u32 = 25;
const IRQ_SCRATCH: u32 = 24;
const RAISE_AT: [u32; 3] = [5, 17, 31];
const GROWING_POLICY: (u32, u32) = (3, 2);
const RAISING_LINKS: usize = 20;
const FIRST_SPIN: u32 = INNER_COUNTER;
const SECOND_SPIN: u32 = 23;
const SIDE_EXIT_POLICIES: [(u32, u32); 3] = [(1, 1), (3, 2), (6, 4)];

fn ring(links: usize, iterations: u32, raise_at: Option<u32>) -> Result<Vec<u32>, UnboundLabel> {
    let mut asm = Asm::new();
    let (start, skip) = (asm.label(), asm.label());
    let loops: Vec<Label> = (0..links).map(|_| asm.label()).collect();
    asm.emit([movz(COUNTER, iterations)]);
    asm.bind(start);
    for (index, &spin) in loops.iter().enumerate() {
        asm.emit([movz(INNER_COUNTER, LINK_SPINS)]);
        if let (0, Some(at)) = (index, raise_at) {
            asm.emit([subs_imm(IRQ_SCRATCH, COUNTER, at)]).b_cond(NOT_EQUAL, skip);
            asm.emit([str(IRQ_VALUE, IRQ_ADDRESS, 0)]);
            asm.bind(skip);
        }
        asm.bind(spin);
        asm.emit([add_imm(0, 0, 1), subs_imm(INNER_COUNTER, INNER_COUNTER, 1)]).b_cond(NOT_EQUAL, spin);
    }
    asm.emit([subs_imm(COUNTER, COUNTER, 1)]).b_cond(NOT_EQUAL, start);
    asm.emit([brk()]);
    asm.finish()
}

fn side_exit_ring(iterations: u32) -> Result<Vec<u32>, UnboundLabel> {
    let mut asm = Asm::new();
    let (spin_first, spin_second, reset_first, reset_second) =
        (asm.label(), asm.label(), asm.label(), asm.label());
    asm.emit([movz(COUNTER, iterations), movz(FIRST_SPIN, LINK_SPINS), movz(SECOND_SPIN, LINK_SPINS)]);
    asm.b(spin_first);
    asm.pad_to_page(1);
    for (spin, counter, reset) in
        [(spin_first, FIRST_SPIN, reset_first), (spin_second, SECOND_SPIN, reset_second)]
    {
        asm.bind(spin);
        asm.emit([add_imm(0, 0, 1), subs_imm(counter, counter, 1)]);
        asm.cbz(counter, reset);
        asm.b(spin);
    }
    asm.pad_to_page(2);
    asm.bind(reset_first);
    asm.emit([movz(FIRST_SPIN, LINK_SPINS)]);
    asm.b(spin_second);
    asm.bind(reset_second);
    asm.emit([movz(SECOND_SPIN, LINK_SPINS), subs_imm(COUNTER, COUNTER, 1)]).b_cond(NOT_EQUAL, spin_first);
    asm.emit([brk()]);
    asm.finish()
}

fn call_ring(calls: usize, iterations: u32) -> Result<Vec<u32>, UnboundLabel> {
    let mut asm = Asm::new();
    let (top, functions) = (asm.label(), (0..calls).map(|_| asm.label()).collect::<Vec<_>>());
    asm.emit([movz(COUNTER, iterations)]);
    asm.bind(top);
    for &function in &functions {
        asm.emit([add_imm(0, 0, 1)]).bl(function);
    }
    asm.emit([subs_imm(COUNTER, COUNTER, 1)]).b_cond(NOT_EQUAL, top);
    asm.emit([brk()]);
    for &function in &functions {
        asm.bind(function);
        asm.emit([add_imm(1, 1, 1), ret()]);
    }
    asm.finish()
}

fn nested(iterations: u32, inner: u32) -> Result<Vec<u32>, UnboundLabel> {
    let mut asm = Asm::new();
    let (outer, around) = (asm.label(), asm.label());
    asm.emit([movz(COUNTER, iterations)]);
    asm.bind(outer);
    asm.emit([add_imm(0, 0, 1), movz(INNER_COUNTER, inner)]);
    asm.bind(around);
    asm.emit([add_imm(1, 1, 1), subs_imm(INNER_COUNTER, INNER_COUNTER, 1)]).b_cond(NOT_EQUAL, around);
    asm.emit([add_imm(2, 2, 1), subs_imm(COUNTER, COUNTER, 1)]).b_cond(NOT_EQUAL, outer);
    asm.emit([brk()]);
    asm.finish()
}

fn loops_across_modules() -> Result<Vec<Scenario>, UnboundLabel> {
    let mut scenarios = Vec::new();
    for links in RING_LINKS {
        scenarios.push(Scenario::new(format!("ring of {links} loops"), ring(links, ITERATIONS, None)?));
    }
    for calls in CALLS {
        scenarios.push(Scenario::new(format!("{calls} calls and returns"), call_ring(calls, ITERATIONS)?));
    }
    scenarios.push(Scenario::new("inner loop inside an outer loop", nested(ITERATIONS, INNER_ITERATIONS)?));
    Ok(scenarios.into_iter().map(|scenario| scenario.with_instruction_cap(INSTRUCTION_CAP)).collect())
}

fn assert_chained(activity: &Activity) {
    assert!(activity.chain_hits > 0, "no transfer stayed in compiled code: {activity:?}");
    assert!(activity.chain_misses > 0, "no transfer ever returned to the run loop: {activity:?}");
}

#[test]
fn loops_that_cross_module_boundaries_stop_at_the_same_instruction_as_the_interpreter_for_every_budget()
-> Result<(), Box<dyn Error>> {
    let activity = check_all(&loops_across_modules()?, &Matrix::every_budget())?;
    assert_chained(&activity);
    Ok(())
}

#[test]
fn loops_that_cross_module_boundaries_agree_for_the_sampled_budgets_and_policies()
-> Result<(), Box<dyn Error>> {
    let activity = check_all(&loops_across_modules()?, &Matrix::sampled())?;
    assert_chained(&activity);
    Ok(())
}

#[test]
fn an_interrupt_that_arrives_between_runs_of_a_chain_stops_it_at_the_same_instruction()
-> Result<(), Box<dyn Error>> {
    let mut scenarios = Vec::new();
    for every in INTERRUPT_EVERY {
        for scenario in loops_across_modules()? {
            let name = format!("{}, interrupt every {every}", scenario.name);
            scenarios.push(Scenario { name, ..scenario }.with_interrupt_every(every));
        }
    }
    let activity = check_all(&scenarios, &Matrix::coarse())?;
    assert_chained(&activity);
    Ok(())
}

#[test]
fn an_interrupt_raised_by_the_guest_while_a_chain_runs_stops_it_at_the_same_instruction()
-> Result<(), Box<dyn Error>> {
    let mut scenarios = Vec::new();
    for raise_at in RAISE_AT {
        let code = ring(RAISING_LINKS, ITERATIONS, Some(raise_at))?;
        let scenario = Scenario::new(format!("ring raising an interrupt at {raise_at}"), code)
            .with_register(IRQ_ADDRESS as usize, IRQ_VA)
            .with_register(IRQ_VALUE as usize, 1)
            .with_instruction_cap(INSTRUCTION_CAP);
        scenarios.push(scenario);
    }
    let activity = check_all(&scenarios, &Matrix::every_budget())?;
    assert_chained(&activity);
    Ok(())
}

#[test]
fn a_chain_replaces_most_returns_to_the_run_loop_in_a_loop_that_spans_two_modules()
-> Result<(), Box<dyn Error>> {
    let scenario = Scenario::new("ring of 20 loops", ring(RING_LINKS[1], ITERATIONS, None)?)
        .with_instruction_cap(INSTRUCTION_CAP);
    let activity = check_all(&[scenario], &Matrix::unbounded())?;
    assert!(
        activity.chain_hits > 4 * activity.chain_misses,
        "the loop kept returning to the run loop: {activity:?}"
    );
    Ok(())
}

#[test]
fn a_region_still_grows_through_exits_that_stay_in_compiled_code() -> Result<(), Box<dyn Error>> {
    let scenario = Scenario::new("ring of 20 loops", ring(RING_LINKS[1], ITERATIONS, None)?)
        .with_instruction_cap(INSTRUCTION_CAP);
    let matrix = Matrix { budgets: vec![UNBOUNDED], warm: vec![true], policies: vec![GROWING_POLICY] };
    let chained = check_with(&[CAPS[0]], &[scenario], &matrix)?;
    assert!(chained.exit_grows > 0, "no region grew along a chained exit: {chained:?}");
    assert!(chained.chain_hits > 0, "{chained:?}");
    Ok(())
}

#[test]
fn a_side_exit_of_a_single_block_module_that_chains_gives_back_the_instructions_it_skipped()
-> Result<(), Box<dyn Error>> {
    let scenario = Scenario::new("self loops leaving through side exits", side_exit_ring(ITERATIONS)?)
        .with_instruction_cap(INSTRUCTION_CAP);
    let matrix = Matrix { policies: SIDE_EXIT_POLICIES.to_vec(), ..Matrix::every_budget() };
    let activity = check_all(&[scenario], &matrix)?;
    assert_chained(&activity);
    Ok(())
}
