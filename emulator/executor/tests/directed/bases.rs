use std::error::Error;

use kwemu_executor::space::{PageKind, data_page};

use crate::asm::{
    Asm, SP, UnboundLabel, add_imm, brk, cmp_imm, csel, ldp, ldp_post, ldp_pre, ldq, ldq_post, ldr, ldr_post,
    ldr_pre, mov, movk, movz, stp, stp_pre, stq, stq_pre, str, str_post, str_pre, subs_imm,
};
use crate::scenario::{Matrix, Scenario, check_all};

const BASE: u64 = 0x400;
const COUNTER: u32 = 28;
const EQUAL: u32 = 0;
const NOT_EQUAL: u32 = 1;
const PAGE_BYTES: u64 = 4096;

fn base(page: usize, offset: u64) -> u64 {
    data_page(page) + offset
}

fn finished(mut asm: Asm) -> Result<Vec<u32>, UnboundLabel> {
    asm.emit([brk()]);
    asm.finish()
}

fn looped(body: impl FnOnce(&mut Asm), iterations: u32) -> Result<Vec<u32>, UnboundLabel> {
    let mut asm = Asm::new();
    asm.emit([movz(COUNTER, iterations)]);
    let top = asm.label();
    asm.bind(top);
    body(&mut asm);
    asm.emit([subs_imm(COUNTER, COUNTER, 1)]);
    asm.b_cond(NOT_EQUAL, top);
    finished(asm)
}

fn accesses_through_aliases(asm: &mut Asm) {
    asm.emit([
        str(0, 19, 0),
        ldr(1, 20, 0),
        str(2, 21, 8),
        ldr(3, 22, 0),
        ldp(4, 5, 20, 0),
        stp(6, 7, 19, 16),
        mov(23, 19),
        ldr(1, 23, 8),
        str(1, 20, 16),
        ldr(2, 19, 16),
        ldq(0, 21, 0),
        stq(1, 20, 16),
        ldr(3, 21, 16),
    ]);
}

#[test]
fn aliased_bases_see_each_others_stores() -> Result<(), Box<dyn Error>> {
    let address = base(2, BASE);
    let make = |name: &str, second: u64, third: u64, fourth: u64, body: Vec<u32>| {
        Scenario::new(name, body)
            .with_register(19, address)
            .with_register(20, second)
            .with_register(21, third)
            .with_register(22, fourth)
    };
    let mut straight = Asm::new();
    accesses_through_aliases(&mut straight);
    let straight = finished(straight)?;
    let looped_code = looped(accesses_through_aliases, 4)?;
    let scenarios = [
        make("alias exact straight", address, address, address + 8, straight.clone()),
        make("alias exact loop", address, address, address + 8, looped_code.clone()),
        make("alias overlapping by one word", address + 8, address + 16, address + 24, straight),
        make("alias overlapping by one byte", address + 1, address + 3, address + 5, looped_code),
    ];
    let activity = check_all(&scenarios, &Matrix::sampled())?;
    assert!(activity.entries > 0, "no module was entered: {activity:?}");
    Ok(())
}

fn frame_with_writeback_chain(asm: &mut Asm) {
    asm.emit([
        stp_pre(29, 30, SP, -64),
        stp(19, 20, SP, 16),
        stp(21, 22, SP, 32),
        ldr(0, SP, 16),
        ldp(19, 20, SP, 16),
        ldp(21, 22, SP, 32),
        ldp_post(29, 30, SP, 64),
        ldr_pre(1, 23, 8),
        ldr_pre(2, 23, 8),
        str_post(3, 23, 16),
        ldr_post(4, 23, -8),
        ldp_pre(5, 6, 24, 16),
        ldp_pre(7, 0, 24, 16),
        stq_pre(0, 25, -32),
        ldq_post(2, 25, 16),
        str_pre(4, 25, -8),
    ]);
}

#[test]
fn writeback_chains_move_the_base_once_per_access() -> Result<(), Box<dyn Error>> {
    let stack = |name: &str, body: Vec<u32>| {
        Scenario::new(name, body)
            .with_register(19, base(2, BASE))
            .with_register(20, base(2, BASE + 64))
            .with_register(21, base(3, BASE))
            .with_register(22, base(3, BASE + 64))
            .with_register(23, base(0, BASE))
            .with_register(24, base(0, 2 * BASE))
            .with_register(25, base(3, 3 * BASE))
    };
    let mut straight = Asm::new();
    frame_with_writeback_chain(&mut straight);
    let scenarios = [
        stack("writeback chain straight", finished(straight)?),
        stack("writeback chain in a loop", looped(frame_with_writeback_chain, 3)?),
    ];
    let activity = check_all(&scenarios, &Matrix::sampled())?;
    assert!(activity.entries > 0, "no module was entered: {activity:?}");
    Ok(())
}

fn several_accesses_with_side_exit(asm: &mut Asm) {
    let side = asm.label();
    let done = asm.label();
    asm.emit([ldr(0, 19, 8), ldr(1, 19, 16), str(1, 19, 24)]);
    asm.cbz(5, side);
    asm.emit([ldr(2, 19, 32), stp(3, 4, 19, 48), ldr(3, 19, 64), ldq(1, 19, 80), stq(1, 19, 96)]);
    asm.b(done);
    asm.bind(side);
    asm.emit([ldr(3, 19, 40), str(0, 19, 56), ldr(2, 19, 504)]);
    asm.bind(done);
    asm.emit([ldr(4, 19, 0), str(4, 19, 8)]);
}

#[test]
fn several_accesses_off_one_base_across_a_side_exit() -> Result<(), Box<dyn Error>> {
    let mut scenarios = Vec::new();
    for taken in [0, 1] {
        for back in [BASE, 200, 100, 40, 8] {
            for next in [PageKind::ReadWrite, PageKind::Unmapped, PageKind::ReadOnly] {
                let mut asm = Asm::new();
                several_accesses_with_side_exit(&mut asm);
                let name = format!("side exit taken {taken} {back} bytes before {next:?}");
                scenarios.push(
                    Scenario::new(name, finished(asm)?)
                        .with_register(19, base(2, PAGE_BYTES - back))
                        .with_register(5, taken)
                        .with_page(3, next),
                );
            }
        }
    }
    let activity = check_all(&scenarios, &Matrix::sampled())?;
    assert!(activity.entries > 0, "no module was entered: {activity:?}");
    Ok(())
}

fn base_loaded_from_memory(asm: &mut Asm) {
    asm.emit([str(20, 19, 0), ldr(1, 19, 8), ldr(19, 19, 0), ldr(2, 19, 8), ldr(3, 19, 16), str(3, 19, 24)]);
}

fn base_overwritten_by_move_wide(asm: &mut Asm, replacement: u32, halfword: u32) {
    asm.emit([ldr(1, 19, 8), ldr(2, 19, 16), movk(19, replacement, halfword), ldr(3, 19, 8), str(3, 19, 16)]);
}

fn base_chain_with_writeback(asm: &mut Asm) {
    asm.emit([
        ldr_pre(1, 19, 8),
        add_imm(19, 19, 16),
        ldr_pre(2, 19, 8),
        mov(19, 20),
        ldr_post(3, 19, 8),
        ldr_post(4, 19, 8),
        str_post(4, 19, 16),
        ldp(5, 6, 20, 0),
        ldp(19, 7, 20, 16),
        ldr(0, 19, 8),
    ]);
}

#[test]
fn a_base_rewritten_between_accesses_is_not_reused() -> Result<(), Box<dyn Error>> {
    let first = base(2, BASE);
    let second = base(3, BASE);
    let low_half = |value: u64| u32::try_from(value & 0xffff).unwrap_or_default();
    let stay_in_page = low_half(first) ^ 0x100;
    let next_page = low_half(first) ^ 0x1000;
    let mut loaded = Asm::new();
    base_loaded_from_memory(&mut loaded);
    let mut stays = Asm::new();
    base_overwritten_by_move_wide(&mut stays, stay_in_page, 0);
    let mut leaves = Asm::new();
    base_overwritten_by_move_wide(&mut leaves, next_page, 0);
    let mut unmapped = Asm::new();
    base_overwritten_by_move_wide(&mut unmapped, 0x1002, 1);
    let mut chain = Asm::new();
    base_chain_with_writeback(&mut chain);
    let bodies = [
        ("base loaded from memory", finished(loaded)?, looped(base_loaded_from_memory, 3)?),
        (
            "base overwritten inside the page",
            finished(stays)?,
            looped(|asm| base_overwritten_by_move_wide(asm, stay_in_page, 0), 3)?,
        ),
        (
            "base overwritten into the next page",
            finished(leaves)?,
            looped(|asm| base_overwritten_by_move_wide(asm, next_page, 0), 3)?,
        ),
        (
            "base overwritten into unmapped memory",
            finished(unmapped)?,
            looped(|asm| base_overwritten_by_move_wide(asm, 0x1002, 1), 3)?,
        ),
        ("base chain with writeback", finished(chain)?, looped(base_chain_with_writeback, 3)?),
    ];
    let mut scenarios = Vec::new();
    for (name, straight, in_loop) in bodies {
        for (shape, code) in [("straight", straight), ("loop", in_loop)] {
            scenarios.push(
                Scenario::new(format!("{name} {shape}"), code)
                    .with_register(19, first)
                    .with_register(20, second),
            );
        }
    }
    let activity = check_all(&scenarios, &Matrix::sampled())?;
    assert!(activity.entries > 0, "no module was entered: {activity:?}");
    Ok(())
}

fn invariant_body(asm: &mut Asm) {
    asm.emit([ldr(0, 19, 8), ldr(1, 19, 16), add_imm(0, 0, 1), str(0, 19, 24), stp(0, 1, 19, 32)]);
}

fn rebase_on_third_iteration(asm: &mut Asm) {
    asm.emit([cmp_imm(true, COUNTER, 3), csel(19, 20, 19, EQUAL)]);
}

fn region_loop(rebase: bool) -> Result<Vec<u32>, UnboundLabel> {
    let mut asm = Asm::new();
    let (second, third) = (asm.label(), asm.label());
    asm.emit([movz(COUNTER, 6)]);
    let top = asm.label();
    asm.bind(top);
    asm.emit([ldr(0, 19, 8), ldr(1, 19, 16)]);
    asm.b(second);
    asm.pad_to_page(1);
    asm.bind(second);
    asm.emit([add_imm(0, 0, 1), str(0, 19, 24), ldr(2, 19, 32)]);
    asm.b(third);
    asm.pad_to_page(2);
    asm.bind(third);
    if rebase {
        rebase_on_third_iteration(&mut asm);
    }
    asm.emit([stp(0, 1, 19, 40), subs_imm(COUNTER, COUNTER, 1)]);
    asm.b_cond(NOT_EQUAL, top);
    finished(asm)
}

#[test]
fn loop_invariant_bases_stay_checked_in_self_loops_and_region_loops() -> Result<(), Box<dyn Error>> {
    let mut scenarios = Vec::new();
    for (shape, offset) in [("mid page", BASE), ("page end", PAGE_BYTES - 48)] {
        for next in [PageKind::ReadWrite, PageKind::Unmapped, PageKind::ReadOnly] {
            let mut rebased = Asm::new();
            rebased.emit([movz(COUNTER, 6)]);
            let top = rebased.label();
            rebased.bind(top);
            invariant_body(&mut rebased);
            rebase_on_third_iteration(&mut rebased);
            rebased.emit([subs_imm(COUNTER, COUNTER, 1)]);
            rebased.b_cond(NOT_EQUAL, top);
            let codes = [
                ("self loop", looped(invariant_body, 6)?),
                ("self loop with a rebase", finished(rebased)?),
                ("region loop", region_loop(false)?),
                ("region loop with a rebase", region_loop(true)?),
            ];
            for (name, code) in codes {
                scenarios.push(
                    Scenario::new(format!("{name} {shape} before {next:?}"), code)
                        .with_register(19, base(2, offset))
                        .with_register(20, base(3, BASE))
                        .with_page(3, next),
                );
            }
        }
    }
    let activity = check_all(&scenarios, &Matrix::sampled())?;
    assert!(activity.entries > 0 && activity.members > 0, "no module or region was entered: {activity:?}");
    Ok(())
}
