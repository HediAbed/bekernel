#![expect(clippy::inline_always)]

use kwemu_mmu::Cpu;
use kwemu_state::Registers;

use crate::abi::OpCursor;
use crate::addr::returns_to_start;
use crate::coherence::quiet;
use crate::guest::Guest;
use crate::kinds::dispatch;
use crate::pass::{Cx, Next, Outcome};

#[derive(Clone, Copy, Debug)]
pub struct Pass {
    pub first: usize,
    pub end_pc: u64,
    pub block_pc: u64,
    pub block_ops: u64,
    pub budget: u64,
}

#[derive(Clone, Copy, Debug)]
struct Extent {
    first: usize,
    end_pc: u64,
}

#[derive(Clone, Copy, Debug)]
struct Lap {
    block_pc: u64,
    block_ops: u64,
}

#[inline(always)]
pub fn run_ops<G: Guest>(guest: &mut G, cpu: &mut Cpu, regs: &mut Registers, pass: Pass) -> Outcome {
    let extent = Extent { first: pass.first, end_pc: pass.end_pc };
    let lap = Lap { block_pc: pass.block_pc, block_ops: pass.block_ops };
    run_laps(guest, (cpu, regs), extent, lap, pass.budget)
}

#[inline(always)]
fn run_laps<G: Guest>(
    guest: &mut G,
    (cpu, regs): (&mut Cpu, &mut Registers),
    extent: Extent,
    lap: Lap,
    budget: u64,
) -> Outcome {
    let start = OpCursor::at(&cpu.ops, extent.first);
    #[cfg(feature = "invariants")]
    assert_block_terminates(cpu, start, lap.block_ops);
    let mut cursor = start;
    let mut left = budget;
    let mut cx = Cx { regs, cpu, guest, end_pc: extent.end_pc };
    loop {
        let next = dispatch(&mut cx, cursor.word(), || cursor.immediate());
        if next != Next::Cont {
            if next == Next::Done
                && returns_to_start(cx.regs.pc, lap.block_pc)
                && left >= lap.block_ops
                && quiet(cx.guest, cx.cpu)
            {
                left -= lap.block_ops;
                cx.regs.pc = 0;
                cursor = start;
                continue;
            }
            return Outcome { next, k: cursor.distance_from(start) as u64, left };
        }
        cursor.advance();
    }
}

#[cfg(feature = "invariants")]
fn assert_block_terminates(cpu: &Cpu, start: OpCursor, block_ops: u64) {
    use kwemu_state::layout::kinds as k;

    let first = start.slot_index();
    let window = usize::try_from(block_ops).unwrap_or(usize::MAX).saturating_add(1);
    let last = first.saturating_add(window).min(cpu.ops.slots.len());
    let ends = cpu.ops.slots[first..last].iter().any(|slot| {
        matches!(
            slot.lo.to_le_bytes()[0],
            k::B | k::BL | k::BR | k::BLR | k::BCOND | k::CBZ | k::TBZ | k::GOTO
        )
    });
    assert!(ends, "no op that leaves the pass within the ops of the block");
}
