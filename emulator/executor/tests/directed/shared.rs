use std::error::Error;

use kwemu_executor::space::{PageKind, data_page};

use crate::asm::{
    Asm, SP, UnboundLabel, add_imm, brk, dc_zva, ic_ivau, ld4_post, ldp, ldp_post, ldp_q, ldq, ldr, ldr_post,
    mov, movz, mrs_fpcr, mrs_nzcv, st4_post, stp, stp_pre, stq, str, str_post, sub_imm, subs_imm,
};
use crate::scenario::{Matrix, Scenario, check_all};

const PAGE_BYTES: u64 = 4096;
const BOUNDARY_PAGE: usize = 2;
const NEIGHBOUR_BELOW: usize = 1;
const NEIGHBOUR_ABOVE: usize = 3;
const MID_PAGE: u64 = 0x400;
const COUNTER: u32 = 28;
const NOT_EQUAL: u32 = 1;
const LOOP_ITERATIONS: u32 = 3;
const BASE: u32 = 19;
const SECOND_BASE: u32 = 20;
const THIRD_BASE: u32 = 21;
const ZERO_BLOCK_BYTES: u64 = 64;
type Body = fn(&mut Asm);
type NamedBody = (&'static str, Body);

const NEIGHBOURS: [PageKind; 4] =
    [PageKind::ReadWrite, PageKind::Unmapped, PageKind::ReadOnly, PageKind::CodeAlias];
const TARGETS: [PageKind; 4] =
    [PageKind::ReadWrite, PageKind::ReadOnly, PageKind::CodeAlias, PageKind::Unmapped];
const DISTANCES_TO_PAGE_END: [u64; 9] = [4, 8, 68, 72, 132, 136, 196, 200, 264];
const STRUCTURE_DISTANCES: [u64; 5] = [40, 72, 100, 136, 200];
const FRAME_OFFSETS: [u64; 6] = [PAGE_BYTES - 200, PAGE_BYTES - 72, PAGE_BYTES - 24, 8, 40, 100];

fn finished(mut asm: Asm) -> Result<Vec<u32>, UnboundLabel> {
    asm.emit([brk()]);
    asm.finish()
}

fn straight(body: impl FnOnce(&mut Asm)) -> Result<Vec<u32>, UnboundLabel> {
    let mut asm = Asm::new();
    body(&mut asm);
    finished(asm)
}

fn looped(body: impl FnOnce(&mut Asm)) -> Result<Vec<u32>, UnboundLabel> {
    let mut asm = Asm::new();
    asm.emit([movz(COUNTER, LOOP_ITERATIONS)]);
    let top = asm.label();
    asm.bind(top);
    body(&mut asm);
    asm.emit([subs_imm(COUNTER, COUNTER, 1)]);
    asm.b_cond(NOT_EQUAL, top);
    finished(asm)
}

fn shapes(body: Body) -> Result<[(&'static str, Vec<u32>); 2], UnboundLabel> {
    Ok([("straight", straight(body)?), ("loop", looped(body)?)])
}

fn page_end_scenario(name: &str, code: Vec<u32>, distance: u64, next: PageKind) -> Scenario {
    Scenario::new(name, code)
        .with_register(BASE as usize, data_page(BOUNDARY_PAGE) + PAGE_BYTES - distance)
        .with_page(NEIGHBOUR_ABOVE, next)
}

fn four_reads(asm: &mut Asm) {
    asm.emit([ldr(0, BASE, 0), ldr(1, BASE, 64), ldr(2, BASE, 128), ldr(3, BASE, 192)]);
}

fn four_writes(asm: &mut Asm) {
    asm.emit([str(0, BASE, 0), str(1, BASE, 64), str(2, BASE, 128), str(3, BASE, 192)]);
}

fn four_reads_downwards(asm: &mut Asm) {
    asm.emit([ldr(0, BASE, 192), ldr(1, BASE, 128), ldr(2, BASE, 64), ldr(3, BASE, 0)]);
}

fn reads_and_writes_mixed(asm: &mut Asm) {
    asm.emit([ldr(0, BASE, 0), str(1, BASE, 72), ldp(2, 3, BASE, 136), stq(1, BASE, 192), ldq(2, BASE, 200)]);
}

#[test]
fn a_shared_check_over_accesses_that_end_in_the_next_page_acts_like_the_interpreter()
-> Result<(), Box<dyn Error>> {
    let bodies: [NamedBody; 4] = [
        ("reads", four_reads),
        ("reads downwards", four_reads_downwards),
        ("writes", four_writes),
        ("mixed", reads_and_writes_mixed),
    ];
    let mut scenarios = Vec::new();
    for distance in DISTANCES_TO_PAGE_END {
        for next in NEIGHBOURS {
            for (name, body) in bodies {
                let label =
                    format!("{name} with the page end {distance} bytes after the base, next {next:?}");
                scenarios.push(page_end_scenario(&label, straight(body)?, distance, next));
            }
        }
    }
    let activity = check_all(&scenarios, &Matrix::coarse())?;
    assert!(activity.entries > 0 && activity.shared > 0, "no shared check was emitted: {activity:?}");
    Ok(())
}

fn frame_in_both_directions(asm: &mut Asm) {
    asm.emit([
        stp_pre(29, 30, BASE, -64),
        stp(1, 2, BASE, 16),
        stp(3, 4, BASE, 32),
        ldr(0, BASE, 48),
        ldp_post(5, 6, BASE, 64),
        ldr(7, BASE, 0),
        ldr(8, BASE, 120),
    ]);
}

fn base_moved_by_immediates(asm: &mut Asm) {
    asm.emit([
        ldr(0, BASE, 0),
        add_imm(BASE, BASE, 32),
        ldr(1, BASE, 8),
        sub_imm(BASE, BASE, 48),
        str(2, BASE, 16),
        ldr(3, BASE, 64),
    ]);
}

fn post_index_walk(asm: &mut Asm) {
    asm.emit([
        ldr_post(0, BASE, 24),
        ldr_post(1, BASE, 24),
        str(1, BASE, 8),
        ldr(2, BASE, 0),
        str_post(3, BASE, -16),
        ldr(4, BASE, 16),
    ]);
}

#[test]
fn a_base_moved_by_a_known_step_between_accesses_reaches_the_pages_the_interpreter_reaches()
-> Result<(), Box<dyn Error>> {
    let bodies: [NamedBody; 3] = [
        ("frame", frame_in_both_directions),
        ("immediate steps", base_moved_by_immediates),
        ("post index walk", post_index_walk),
    ];
    let mut scenarios = Vec::new();
    for offset in FRAME_OFFSETS {
        for neighbour in [PageKind::ReadWrite, PageKind::Unmapped, PageKind::ReadOnly] {
            for (name, body) in bodies {
                for (shape, code) in shapes(body)? {
                    scenarios.push(
                        Scenario::new(format!("{name} {shape} at {offset} next to {neighbour:?}"), code)
                            .with_register(BASE as usize, data_page(BOUNDARY_PAGE) + offset)
                            .with_page(NEIGHBOUR_BELOW, neighbour)
                            .with_page(NEIGHBOUR_ABOVE, neighbour),
                    );
                }
            }
        }
    }
    let activity = check_all(&scenarios, &Matrix::coarse())?;
    assert!(activity.entries > 0 && activity.shared > 0, "no shared check was emitted: {activity:?}");
    Ok(())
}

fn read_read_write(asm: &mut Asm) {
    asm.emit([ldr(0, BASE, 0), ldr(1, BASE, 8), str(2, BASE, 16)]);
}

fn write_read_read(asm: &mut Asm) {
    asm.emit([str(2, BASE, 0), ldr(0, BASE, 8), ldr(1, BASE, 16)]);
}

fn read_write_read(asm: &mut Asm) {
    asm.emit([ldr(0, BASE, 0), str(2, BASE, 8), ldr(1, BASE, 16)]);
}

fn vectors_read_then_write(asm: &mut Asm) {
    asm.emit([ldp_q(0, 1, BASE, 0), ldq(2, BASE, 32), stq(2, BASE, 48), stp(3, 4, BASE, 64)]);
}

#[test]
fn a_read_that_starts_a_shared_check_does_not_hide_a_page_that_cannot_be_written()
-> Result<(), Box<dyn Error>> {
    let bodies: [NamedBody; 4] = [
        ("read read write", read_read_write),
        ("write read read", write_read_read),
        ("read write read", read_write_read),
        ("vector reads then writes", vectors_read_then_write),
    ];
    let mut scenarios = Vec::new();
    for target in TARGETS {
        for (name, body) in bodies {
            for (shape, code) in shapes(body)? {
                scenarios.push(
                    Scenario::new(format!("{name} {shape} on a {target:?} page"), code)
                        .with_register(BASE as usize, data_page(BOUNDARY_PAGE) + MID_PAGE)
                        .with_page(BOUNDARY_PAGE, target),
                );
            }
        }
    }
    let activity = check_all(&scenarios, &Matrix::sampled())?;
    assert!(activity.entries > 0 && activity.shared > 0, "no shared check was emitted: {activity:?}");
    Ok(())
}

fn base_replaced_by_a_flags_read(asm: &mut Asm) {
    asm.emit([ldr(0, BASE, 8), ldr(1, BASE, 16), mrs_nzcv(BASE), ldr(2, BASE, 24), str(3, BASE, 32)]);
}

fn base_replaced_by_a_control_register_read(asm: &mut Asm) {
    asm.emit([ldr(0, BASE, 8), ldr(1, BASE, 16), mrs_fpcr(BASE), ldr(2, BASE, 24), str(3, BASE, 32)]);
}

fn base_advanced_by_a_structure_store(asm: &mut Asm) {
    asm.emit([
        ldr(0, BASE, 8),
        ldr(1, BASE, 16),
        st4_post(4, BASE),
        ldr(2, BASE, 0),
        ldr(3, BASE, 8),
        str(5, BASE, 16),
    ]);
}

fn base_advanced_by_a_structure_load(asm: &mut Asm) {
    asm.emit([str(0, BASE, 8), ldr(1, BASE, 16), ld4_post(4, BASE), ldr(2, BASE, 0), str(3, BASE, 8)]);
}

fn memory_zeroed_by_a_call_out(asm: &mut Asm) {
    asm.emit([
        str(1, SECOND_BASE, 0),
        str(2, SECOND_BASE, 8),
        dc_zva(SECOND_BASE),
        ldr(3, SECOND_BASE, 0),
        ldr(4, SECOND_BASE, 8),
        str(5, SECOND_BASE, 16),
    ]);
}

fn code_invalidated_by_a_call_out(asm: &mut Asm) {
    asm.emit([ldr(0, SECOND_BASE, 8), ldr(1, SECOND_BASE, 16), ic_ivau(THIRD_BASE), ldr(2, SECOND_BASE, 24)]);
    asm.emit([str(3, SECOND_BASE, 32), mov(5, SECOND_BASE), ldr(4, THIRD_BASE, 8)]);
}

fn registers_untouched_by_a_call_out(asm: &mut Asm) {
    asm.emit([
        ldr(0, BASE, 0),
        mrs_fpcr(6),
        ldr(1, BASE, 8),
        str(1, BASE, 16),
        mrs_nzcv(7),
        ldp(2, 3, BASE, 24),
    ]);
}

fn call_out_scenarios(
    name: &str,
    body: Body,
    registers: &[(usize, u64)],
) -> Result<Vec<Scenario>, UnboundLabel> {
    let mut scenarios = Vec::new();
    for (shape, code) in shapes(body)? {
        let mut scenario = Scenario::new(format!("{name} {shape}"), code);
        for (index, value) in registers {
            scenario = scenario.with_register(*index, *value);
        }
        scenarios.push(scenario);
    }
    Ok(scenarios)
}

#[test]
fn an_access_after_a_call_out_never_uses_what_was_cached_before_it() -> Result<(), Box<dyn Error>> {
    let block = data_page(BOUNDARY_PAGE) + MID_PAGE;
    let aligned_block = block - block % ZERO_BLOCK_BYTES;
    let mut scenarios = call_out_scenarios(
        "a base replaced by a flags read",
        base_replaced_by_a_flags_read,
        &[(BASE as usize, block)],
    )?;
    scenarios.extend(call_out_scenarios(
        "a base replaced by a control register read",
        base_replaced_by_a_control_register_read,
        &[(BASE as usize, block)],
    )?);
    scenarios.extend(call_out_scenarios(
        "memory zeroed by a data cache operation",
        memory_zeroed_by_a_call_out,
        &[(SECOND_BASE as usize, aligned_block)],
    )?);
    scenarios.extend(call_out_scenarios(
        "code invalidated by an instruction cache operation",
        code_invalidated_by_a_call_out,
        &[(SECOND_BASE as usize, block), (THIRD_BASE as usize, data_page(NEIGHBOUR_ABOVE) + MID_PAGE)],
    )?);
    let advancing: [NamedBody; 2] = [
        ("a base advanced by a structure store", base_advanced_by_a_structure_store),
        ("a base advanced by a structure load", base_advanced_by_a_structure_load),
    ];
    for (name, body) in advancing {
        for distance in STRUCTURE_DISTANCES {
            for next in [PageKind::ReadWrite, PageKind::Unmapped, PageKind::ReadOnly] {
                scenarios.extend(
                    call_out_scenarios(
                        &format!("{name}, page end {distance} bytes after the base, next {next:?}"),
                        body,
                        &[(BASE as usize, data_page(BOUNDARY_PAGE) + PAGE_BYTES - distance)],
                    )?
                    .into_iter()
                    .map(|scenario| scenario.with_page(NEIGHBOUR_ABOVE, next)),
                );
            }
        }
    }
    for distance in [12, 28, 52] {
        scenarios.extend(
            call_out_scenarios(
                &format!("registers kept by a call out, page end {distance} bytes after the base"),
                registers_untouched_by_a_call_out,
                &[(BASE as usize, data_page(BOUNDARY_PAGE) + PAGE_BYTES - distance)],
            )?
            .into_iter()
            .map(|scenario| scenario.with_page(NEIGHBOUR_ABOVE, PageKind::Unmapped)),
        );
    }
    let activity = check_all(&scenarios, &Matrix::sampled())?;
    assert!(activity.entries > 0 && activity.shared > 0, "no shared check was emitted: {activity:?}");
    Ok(())
}

fn alias_and_stack_frame(asm: &mut Asm) {
    asm.emit([
        stp_pre(29, 30, SP, -48),
        stp(19, 20, SP, 16),
        ldr(0, SP, 32),
        mov(BASE, SP),
        ldr(1, BASE, 16),
        str(2, BASE, 24),
        ldp_post(19, 20, SP, 48),
    ]);
}

#[test]
fn the_stack_pointer_and_a_copy_of_it_are_checked_independently() -> Result<(), Box<dyn Error>> {
    let mut scenarios = Vec::new();
    for offset in [PAGE_BYTES - 40, PAGE_BYTES - 16, 8, 56, MID_PAGE] {
        for neighbour in [PageKind::ReadWrite, PageKind::Unmapped, PageKind::ReadOnly] {
            for (shape, code) in shapes(alias_and_stack_frame)? {
                let mut scenario =
                    Scenario::new(format!("stack frame {shape} at {offset} next to {neighbour:?}"), code)
                        .with_page(NEIGHBOUR_BELOW, neighbour)
                        .with_page(NEIGHBOUR_ABOVE, neighbour);
                scenario.registers.sp = data_page(BOUNDARY_PAGE) + offset;
                scenarios.push(scenario);
            }
        }
    }
    let activity = check_all(&scenarios, &Matrix::coarse())?;
    assert!(activity.entries > 0 && activity.shared > 0, "no shared check was emitted: {activity:?}");
    Ok(())
}
