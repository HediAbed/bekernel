use kwemu_state::layout::values;

use crate::dispatch;
use crate::emit::Emit;
use crate::locals::{L_CODE, L_CPU, L_E, L_NPC, L_VA};
use crate::offsets::{DTLB_MASK, TLB_ADD_OFF};
use crate::placement::Placement;
use crate::slots::QWORD_ALIGNMENT;
use crate::wasm::{I64_ADD, I64_AND, I64_LOAD, I64_NE, I64_SHR_U, IF, VOID_T};

pub const CODE_DONE: u64 = values::CODE_DONE as u64;
pub const CODE_DONE_SIDE: u64 = values::CODE_DONE_SIDE as u64;
pub const CODE_DONE_STOP: u64 = values::CODE_DONE_STOP as u64;
pub const CODE_SIDE: u64 = values::CODE_SIDE as u64;
pub const INSTRUCTION_BYTES: u64 = 4;
const TLB_INDEX_SHIFT: u64 = 8;
const PAGE_SHIFT: u64 = 12;

impl Emit<'_> {
    pub fn exit(&mut self, npc: u64, code: u64) {
        dispatch::sync(self);
        Placement::relative(self, npc);
        self.set(L_NPC);
        self.k64(code);
        self.set(L_CODE);
    }

    pub fn hand_back(&mut self, k: usize, pc: u64) {
        self.exit(pc, k as u64);
        self.br_exit();
    }

    pub fn tlb_check(&mut self, k: usize, pc: u64, tlb_off: u64, size: u64) {
        self.tlb_probe(k, pc, tlb_off, size);
        self.addr();
    }

    pub fn tlb_probe(&mut self, k: usize, pc: u64, tlb_off: u64, size: u64) {
        self.x.checks = self.x.checks.saturating_add(1);
        self.get(L_CPU);
        self.get(L_VA);
        self.k64(TLB_INDEX_SHIFT);
        self.op(I64_SHR_U);
        self.k64(DTLB_MASK);
        self.op(I64_AND);
        self.op(I64_ADD);
        self.tee(L_E);
        self.addr();
        self.mem(I64_LOAD, QWORD_ALIGNMENT, tlb_off);
        self.get(L_VA);
        if size > 1 {
            self.k64(size - 1);
            self.op(I64_ADD);
        }
        self.k64(PAGE_SHIFT);
        self.op(I64_SHR_U);
        self.op(I64_NE);
        self.open(IF, VOID_T);
        self.hand_back(k, pc);
        self.close();
        self.get(L_E);
        self.addr();
        self.mem(I64_LOAD, QWORD_ALIGNMENT, tlb_off + TLB_ADD_OFF);
        self.get(L_VA);
        self.op(I64_ADD);
    }
}
