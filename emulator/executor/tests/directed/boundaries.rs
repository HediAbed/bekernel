use std::error::Error;

use kwemu_executor::space::{PageKind, data_page};

use crate::asm::{
    Asm, UnboundLabel, add_imm, brk, cmp_imm, csel, ldp, ldp_q, ldq, ldr, ldr_post, movz, stp, stp_q, stq,
    str, str_post, subs_imm,
};
use crate::scenario::{Matrix, Scenario, check_all};

const PAGE_BYTES: u64 = 4096;
const COUNTER: u32 = 28;
const NOT_EQUAL: u32 = 1;
const LESS_THAN: u32 = 11;
const ENDS_BEFORE_PAGE_END: [u64; 14] = [1, 2, 4, 7, 8, 9, 12, 15, 16, 17, 24, 31, 32, 33];
const WALK_ITERATIONS: u32 = 8;
const RING_ITERATIONS: u32 = 10;

fn reads() -> Vec<u32> {
    vec![
        ldr(0, 19, 0),
        ldr(1, 19, 8),
        ldr(2, 19, 16),
        ldp(3, 4, 19, 0),
        ldq(1, 19, 0),
        ldp_q(2, 3, 19, 0),
        brk(),
    ]
}

fn writes() -> Vec<u32> {
    vec![
        str(0, 19, 0),
        str(1, 19, 8),
        str(2, 19, 16),
        stp(3, 4, 19, 0),
        stq(1, 19, 0),
        stp_q(2, 3, 19, 0),
        brk(),
    ]
}

fn walking_reads_and_writes() -> Result<Vec<u32>, UnboundLabel> {
    let mut asm = Asm::new();
    asm.emit([movz(COUNTER, WALK_ITERATIONS)]);
    let top = asm.label();
    asm.bind(top);
    asm.emit([ldr_post(0, 19, 8), str_post(0, 19, 8), subs_imm(COUNTER, COUNTER, 1)]);
    asm.b_cond(NOT_EQUAL, top);
    asm.emit([brk()]);
    asm.finish()
}

#[test]
fn a_span_that_crosses_a_page_end_faults_or_succeeds_like_the_interpreter() -> Result<(), Box<dyn Error>> {
    let mut scenarios = Vec::new();
    for back in ENDS_BEFORE_PAGE_END {
        for next in [PageKind::ReadWrite, PageKind::Unmapped, PageKind::ReadOnly] {
            for (shape, code) in
                [("reads", reads()), ("writes", writes()), ("walk", walking_reads_and_writes()?)]
            {
                scenarios.push(
                    Scenario::new(format!("{shape} {back} bytes before the page end, next {next:?}"), code)
                        .with_register(19, data_page(2) + PAGE_BYTES - back)
                        .with_page(3, next),
                );
            }
        }
    }
    let activity = check_all(&scenarios, &Matrix::coarse())?;
    assert!(activity.entries > 0, "no module was entered: {activity:?}");
    Ok(())
}

fn member_ring(side_exit: bool) -> Result<Vec<u32>, UnboundLabel> {
    let mut asm = Asm::new();
    let (second, third, skip) = (asm.label(), asm.label(), asm.label());
    asm.emit([movz(COUNTER, RING_ITERATIONS)]);
    let top = asm.label();
    asm.bind(top);
    asm.emit([ldr(0, 19, 8), add_imm(0, 0, 1), cmp_imm(true, 0, 7)]);
    asm.b(second);
    asm.pad_to_page(1);
    asm.bind(second);
    asm.emit([csel(1, 0, 2, LESS_THAN), str(1, 19, 16)]);
    if side_exit {
        asm.cbz(5, skip);
        asm.emit([ldr(2, 19, 24)]);
        asm.bind(skip);
    }
    asm.b(third);
    asm.pad_to_page(2);
    asm.bind(third);
    asm.emit([ldp(4, 6, 19, 32), stp(6, 4, 19, 48), subs_imm(COUNTER, COUNTER, 1)]);
    asm.b_cond(NOT_EQUAL, top);
    asm.emit([brk()]);
    asm.finish()
}

#[test]
fn a_stop_at_every_member_boundary_for_every_small_budget() -> Result<(), Box<dyn Error>> {
    let base = data_page(2) + 0x400;
    let scenarios = [
        Scenario::new("member ring", member_ring(false)?).with_register(19, base),
        Scenario::new("member ring with a side exit taken", member_ring(true)?)
            .with_register(19, base)
            .with_register(5, 0),
        Scenario::new("member ring with a side exit not taken", member_ring(true)?)
            .with_register(19, base)
            .with_register(5, 1),
    ];
    let activity = check_all(&scenarios, &Matrix::every_budget())?;
    assert!(activity.members > 0, "no region was formed: {activity:?}");
    Ok(())
}
