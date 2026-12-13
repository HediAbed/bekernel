use std::error::Error;

use kwemu_executor::encode::branch::supervisor_call;
use kwemu_executor::program::Step;
use kwemu_executor::space::{CODE_BASE, PageKind, data_page};

use crate::asm::{
    Asm, UnboundLabel, add_imm, brk, cmp_imm, csel, ldp, ldr, mov, movz, mrs_nzcv, stp, str, subs_imm,
};
use crate::scenario::{Matrix, Scenario, UNBOUNDED, check_all};

const COUNTER: u32 = 28;
const BASE: u32 = 19;
const NOT_EQUAL: u32 = 1;
const LESS_THAN: u32 = 11;
const DATA_PAGE: usize = 2;
const BASE_OFFSET: u64 = 0x100;
const RUNS: usize = 12;
const LOOP_ITERATIONS: u32 = 8;
const RING_ITERATIONS: u32 = 10;
const NZCV_PATTERNS: [u32; 2] = [0xa000_0000, 0x4000_0000];
const POLICIES: [(u32, u32); 2] = [(1, 1), (3, 2)];
const COUNT_LEADING_ZEROS: u32 = 0xdac0_1000;
const SOURCE_SHIFT: u32 = 5;
const DATA_KINDS: [PageKind; 3] = [PageKind::ReadWrite, PageKind::Unmapped, PageKind::ReadOnly];

fn clz(rd: u32, rn: u32) -> u32 {
    COUNT_LEADING_ZEROS | rn << SOURCE_SHIFT | rd
}

fn repeated(name: String, code: Vec<u32>, kind: PageKind) -> Scenario {
    let steps = (0..RUNS)
        .map(|run| Step {
            budget: UNBOUNDED,
            pc: Some(CODE_BASE),
            vectors: Vec::new(),
            nzcv: Some(NZCV_PATTERNS[run % NZCV_PATTERNS.len()]),
        })
        .collect();
    Scenario::new(name, code)
        .with_register(BASE as usize, data_page(DATA_PAGE) + BASE_OFFSET)
        .with_page(DATA_PAGE, kind)
        .with_steps(steps)
}

fn warm_and_cold() -> Matrix {
    Matrix { budgets: vec![UNBOUNDED], warm: vec![true, false], policies: POLICIES.to_vec() }
}

fn registers_written_before_a_load() -> Vec<u32> {
    vec![
        movz(1, 7),
        movz(2, 9),
        add_imm(3, 1, 2),
        mov(4, 3),
        ldr(5, BASE, 0),
        add_imm(6, 5, 1),
        add_imm(7, 4, 3),
        str(6, BASE, 8),
        supervisor_call(0),
    ]
}

fn flags_written_before_a_load() -> Vec<u32> {
    vec![cmp_imm(true, 0, 5), ldr(5, BASE, 0), csel(6, 0, 1, LESS_THAN), mrs_nzcv(7), supervisor_call(0)]
}

fn flags_read_before_they_are_written() -> Vec<u32> {
    vec![csel(6, 0, 1, LESS_THAN), cmp_imm(true, 0, 5), ldr(5, BASE, 0), mrs_nzcv(7), supervisor_call(0)]
}

fn generic_call_that_rewrites_a_written_register() -> Vec<u32> {
    vec![movz(1, 5), clz(1, 2), add_imm(3, 1, 1), str(3, BASE, 0), supervisor_call(0)]
}

fn written_registers_in_a_loop() -> Result<Vec<u32>, UnboundLabel> {
    let mut asm = Asm::new();
    let top = asm.label();
    asm.emit([movz(COUNTER, LOOP_ITERATIONS)]);
    asm.bind(top);
    asm.emit([
        movz(1, 3),
        add_imm(2, 1, 1),
        ldr(5, BASE, 0),
        add_imm(6, 5, 2),
        str(6, BASE, 8),
        subs_imm(COUNTER, COUNTER, 1),
    ]);
    asm.b_cond(NOT_EQUAL, top);
    asm.emit([brk()]);
    asm.finish()
}

fn members_that_all_write_before_they_read() -> Result<Vec<u32>, UnboundLabel> {
    let mut asm = Asm::new();
    let (second, third, top) = (asm.label(), asm.label(), asm.label());
    asm.emit([movz(COUNTER, RING_ITERATIONS)]);
    asm.bind(top);
    asm.emit([movz(5, 1), add_imm(6, 5, 2), ldr(0, BASE, 8), add_imm(0, 0, 1), add_imm(0, 0, 6)]);
    asm.b(second);
    asm.pad_to_page(1);
    asm.bind(second);
    asm.emit([movz(5, 3), add_imm(6, 5, 4), str(0, BASE, 16), add_imm(0, 6, 1)]);
    asm.b(third);
    asm.pad_to_page(2);
    asm.bind(third);
    asm.emit([
        movz(5, 5),
        add_imm(6, 5, 6),
        ldp(4, 7, BASE, 32),
        stp(6, 5, BASE, 48),
        subs_imm(COUNTER, COUNTER, 1),
    ]);
    asm.b_cond(NOT_EQUAL, top);
    asm.emit([brk()]);
    asm.finish()
}

#[test]
fn a_block_that_writes_registers_before_reading_them_leaves_them_as_the_interpreter_does()
-> Result<(), Box<dyn Error>> {
    let scenarios: Vec<Scenario> = DATA_KINDS
        .into_iter()
        .map(|kind| {
            repeated(
                format!("writes then a load, data page {kind:?}"),
                registers_written_before_a_load(),
                kind,
            )
        })
        .collect();
    let activity = check_all(&scenarios, &warm_and_cold())?;
    assert!(activity.entries > 0, "no module was entered: {activity:?}");
    Ok(())
}

#[test]
fn a_loop_that_writes_registers_before_reading_them_stops_at_every_budget_like_the_interpreter()
-> Result<(), Box<dyn Error>> {
    let code = written_registers_in_a_loop()?;
    let scenarios: Vec<Scenario> = DATA_KINDS
        .into_iter()
        .map(|kind| {
            Scenario::new(format!("self loop, data page {kind:?}"), code.clone())
                .with_register(BASE as usize, data_page(DATA_PAGE) + BASE_OFFSET)
                .with_page(DATA_PAGE, kind)
        })
        .collect();
    let activity = check_all(&scenarios, &Matrix::every_budget())?;
    assert!(activity.entries > 0, "no module was entered: {activity:?}");
    Ok(())
}

#[test]
fn flags_written_before_a_load_reach_the_interpreter_exactly_when_the_load_hands_back()
-> Result<(), Box<dyn Error>> {
    let mut scenarios = Vec::new();
    for kind in DATA_KINDS {
        scenarios.push(repeated(
            format!("flags written first, data page {kind:?}"),
            flags_written_before_a_load(),
            kind,
        ));
        scenarios.push(repeated(
            format!("flags read first, data page {kind:?}"),
            flags_read_before_they_are_written(),
            kind,
        ));
    }
    let activity = check_all(&scenarios, &warm_and_cold())?;
    assert!(activity.entries > 0, "no module was entered: {activity:?}");
    Ok(())
}

#[test]
fn a_register_written_by_the_prefix_and_rewritten_by_a_generic_call_is_loaded_again_after_the_call()
-> Result<(), Box<dyn Error>> {
    let scenario = repeated(
        String::from("write, generic call, read"),
        generic_call_that_rewrites_a_written_register(),
        PageKind::ReadWrite,
    );
    let activity = check_all(&[scenario], &warm_and_cold())?;
    assert!(
        activity.translated.contains_key("generic Call"),
        "no word went through a generic call: {activity:?}"
    );
    Ok(())
}

#[test]
fn members_that_all_write_registers_before_reading_them_stop_at_every_boundary_like_the_interpreter()
-> Result<(), Box<dyn Error>> {
    let scenario = Scenario::new("three members writing first", members_that_all_write_before_they_read()?)
        .with_register(BASE as usize, data_page(DATA_PAGE) + BASE_OFFSET);
    let activity = check_all(&[scenario], &Matrix::every_budget())?;
    assert!(activity.members > 0, "no region was formed: {activity:?}");
    Ok(())
}
