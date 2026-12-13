use kwemu_executor::encode::branch::supervisor_call;
use std::error::Error;

use kwemu_executor::encode::integer::conditional_compare;
use kwemu_executor::encode::system::{SystemRegister, read_system};
use kwemu_executor::program::Step;
use kwemu_executor::space::{CODE_BASE, data_page};

use crate::asm::{Asm, UnboundLabel, add_imm, cmn_imm, cmp_imm, csel, cset, movk, movz, str};
use crate::scenario::{Matrix, Scenario, UNBOUNDED, check_all};

const CONDITIONS: u32 = 16;
const NZCV_VALUES: u32 = 16;
const NZCV_SHIFT: u32 = 28;
const EDGES: [u64; 8] =
    [0, 1, u64::MAX, 0x8000_0000_0000_0000, 0x7fff_ffff_ffff_ffff, 0x8000_0000, 0x7fff_ffff, 0xffff_ffff];
const RESULT_STRIDE: u32 = 40;
const HALFWORD_MASK: u64 = 0xffff;
const HALFWORD_BITS: u32 = 16;
const HALFWORDS: u32 = 4;
const COMPARE_IMMEDIATE: u32 = 3;

fn consume_flags(asm: &mut Asm, condition: u32, slot: u32) {
    let (taken, join) = (asm.label(), asm.label());
    asm.emit([csel(2, 3, 4, condition), cset(5, condition), read_system(SystemRegister::Nzcv, 6)]);
    asm.b_cond(condition, taken);
    asm.emit([add_imm(10, 10, 1)]);
    asm.b(join);
    asm.bind(taken);
    asm.emit([add_imm(11, 11, 1)]);
    asm.bind(join);
    asm.emit([
        conditional_compare(true, true, true, (condition, 0), (1, COMPARE_IMMEDIATE)),
        read_system(SystemRegister::Nzcv, 8),
    ]);
    let at = slot * RESULT_STRIDE;
    asm.emit([
        str(2, 19, at),
        str(5, 19, at + 8),
        str(6, 19, at + 16),
        str(8, 19, at + 24),
        str(10, 19, at + 32),
    ]);
}

fn comparison(condition: u32, negate: bool, wide: bool) -> Result<Vec<u32>, UnboundLabel> {
    let mut asm = Asm::new();
    for (slot, value) in (0..).zip(EDGES) {
        asm.emit(constant(1, value));
        asm.emit([if negate { cmn_imm(wide, 1, 0) } else { cmp_imm(wide, 1, 0) }]);
        consume_flags(&mut asm, condition, slot);
    }
    asm.emit([supervisor_call(0)]);
    asm.finish()
}

fn halfword_of(value: u64, halfword: u32) -> u32 {
    u32::try_from((value >> (HALFWORD_BITS * halfword)) & HALFWORD_MASK).unwrap_or_default()
}

fn constant(rd: u32, value: u64) -> Vec<u32> {
    let mut words = vec![movz(rd, halfword_of(value, 0))];
    for halfword in 1..HALFWORDS {
        let part = halfword_of(value, halfword);
        if part != 0 {
            words.push(movk(rd, part, halfword));
        }
    }
    words
}

fn every_flag_state() -> Vec<Step> {
    (0..NZCV_VALUES)
        .map(|nzcv| Step {
            budget: UNBOUNDED,
            pc: Some(CODE_BASE),
            vectors: Vec::new(),
            nzcv: Some(nzcv << NZCV_SHIFT),
        })
        .collect()
}

#[test]
fn every_condition_after_compare_with_zero_for_every_flag_state() -> Result<(), Box<dyn Error>> {
    let mut scenarios = Vec::new();
    for condition in 0..CONDITIONS {
        for negate in [false, true] {
            for wide in [false, true] {
                let name = format!("condition {condition} negate {negate} wide {wide}");
                scenarios.push(
                    Scenario::new(name, comparison(condition, negate, wide)?)
                        .with_register(19, data_page(2))
                        .with_steps(every_flag_state()),
                );
            }
        }
    }
    let activity = check_all(&scenarios, &Matrix::unbounded())?;
    assert!(activity.entries > 0, "no module was entered: {activity:?}");
    Ok(())
}
