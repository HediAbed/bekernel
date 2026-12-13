#![expect(clippy::inline_always)]

use kwemu_exec::{Completion, Group, route};
use kwemu_mmu::counting::{COUNTING, count};
use kwemu_mmu::types::GENERIC_GROUPS;
use kwemu_state::TrapKind;

use crate::fields::{amount_of, aux};
use crate::guest::Guest;
use crate::pass::{Cx, Next};

pub const JIT_RETIRED: u64 = kwemu_state::layout::values::GENERIC_RETIRED as u64;
pub const JIT_HAND_BACK: u64 = kwemu_state::layout::values::GENERIC_HAND_BACK as u64;
pub const JIT_END_BLOCK: u64 = kwemu_state::layout::values::GENERIC_END_BLOCK as u64;

const _: () = assert!(Group::ALL.len() == GENERIC_GROUPS);

#[inline(never)]
pub fn exec_generic<G: Guest>(cx: &mut Cx<'_, G>, raw: u32, pc: u64) -> Next {
    cx.regs.pc = pc;
    match cx.guest.exec(cx.cpu, cx.regs, raw) {
        Completion::Next => {
            if cx.cpu.front.smc != 0 {
                return Next::Stop;
            }
            cx.regs.pc = 0;
            Next::Cont
        }
        Completion::Trap => {
            if cx.cpu.hart.trap == TrapKind::Counter as u32 {
                Next::Counter
            } else {
                Next::Trap
            }
        }
        Completion::Fault => Next::Fault,
        Completion::Jump | Completion::Unported => unreachable!(),
    }
}

#[inline(always)]
pub fn generic_op<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    exec_generic(cx, amount_of(aux(w)), imm)
}

#[must_use]
pub fn jit_generic<G: Guest>(cx: &mut Cx<'_, G>, raw: u32, pc: u64) -> u64 {
    if COUNTING {
        count(&mut cx.cpu.tail.counters.generic_group[route(raw) as usize], 1);
    }
    match exec_generic(cx, raw, pc) {
        Next::Cont => JIT_RETIRED,
        Next::Stop => {
            cx.cpu.front.smc = 0;
            JIT_END_BLOCK
        }
        _ => JIT_HAND_BACK,
    }
}
