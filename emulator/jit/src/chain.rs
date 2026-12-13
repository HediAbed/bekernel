use kwemu_mmu::counting::COUNTING;
use kwemu_mmu::transfer::{
    BLOCK_OFFSET_MASK, FOLD_SHIFT, GENERATION_SHIFT, INDEX_SHIFT, INSTRUCTION_SHIFT, NINSN_MASK, NINSN_SHIFT,
    SET_BYTES_SHIFT, SLOT_MASK, SLOT_SHIFT,
};
use kwemu_mmu::types::TRANSFER_SETS;
use kwemu_state::layout::values::PAGE_CLOSED;

use crate::control::{CODE_DONE, CODE_DONE_SIDE, CODE_SIDE};
use crate::emit::Emit;
use crate::locals::{L_CODE, L_CPU, L_E, L_IRQ, L_JL, L_NPC, L_T, L_VA, L_X};
use crate::offsets::{
    BLOCK_HITS_OFF, CHAIN_HITS_OFF, CUR_SLOT_OFF, JIT_CUR_OFF, JIT_GROW_OFF, JIT_PAGE_OFF, JIT_SIZE_OFF,
    PAGE_ENTRY_SHIFT, SIZE_ENTRY_SHIFT, STAMP_OFF, XFER_INFO_OFF, XFER_OFF, XFER_WAY_BYTES,
};
use crate::prologue::poll;
use crate::slots::QWORD_ALIGNMENT;
use crate::wasm::{
    BLOCK, BR, BR_IF, I32_WRAP, I64_ADD, I64_AND, I64_EQ, I64_EQZ, I64_GE_S, I64_GE_U, I64_LOAD,
    I64_LOAD16_U, I64_LOAD32_U, I64_LT_U, I64_MUL, I64_NE, I64_SHL, I64_SHR_U, I64_STORE, I64_STORE32,
    I64_SUB, I64_XOR, IF, RETURN_CALL_INDIRECT, SELECT, VOID_T,
};

const WORD_ALIGNMENT: u8 = 2;
const HALF_ALIGNMENT: u8 = 1;
const CHAINED_CODES: u64 = 2;
const SET_SHIFT_LEFT: u64 = (SET_BYTES_SHIFT - INSTRUCTION_SHIFT) as u64;
const SET_SHIFT_RIGHT: u64 = (FOLD_SHIFT - SET_BYTES_SHIFT) as u64;
const SET_BYTE_MASK: u64 = ((TRANSFER_SETS - 1) as u64) << SET_BYTES_SHIFT;
const FIRST_WAY_OFF: u64 = 0;
const KIB_SHIFT: u64 = 10;
const NINSN_FIELD_SHIFT: u64 = NINSN_SHIFT as u64;
const SLOT_FIELD_SHIFT: u64 = SLOT_SHIFT as u64;
const INDEX_FIELD_SHIFT: u64 = INDEX_SHIFT as u64;
const GENERATION_FIELD_SHIFT: u64 = GENERATION_SHIFT as u64;
const ONE: u64 = 1;
const INDIRECT_TYPE: u64 = 0;
const INDIRECT_TABLE: u64 = 0;
const L_TARGET: u32 = L_T;
const L_OWN: u32 = L_T + 1;
const L_HITS: u32 = L_T + 2;
const L_BLOCK: u32 = L_T + 3;
const SIGN_BIT: u64 = 1 << (u64::BITS - 1);
const _: () = assert!(PAGE_CLOSED == SIGN_BIT);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChainExit {
    pub side_ninsn: Option<u64>,
    pub can_grow: bool,
}

impl Emit<'_> {
    fn branch_to(&mut self, kind: u8, label: u32) {
        self.op(kind);
        self.uleb(u64::from(self.nest.wrapping_sub(label)));
    }

    fn open_label(&mut self) -> u32 {
        self.open(BLOCK, VOID_T);
        self.nest
    }

    fn refund_side_exit(&mut self, ninsn: u64) {
        self.get(L_CODE);
        self.k64(CODE_SIDE);
        self.op(I64_GE_U);
        self.open(IF, VOID_T);
        self.get(L_JL);
        self.k64(ninsn.saturating_sub(ONE) + CODE_SIDE);
        self.op(I64_ADD);
        self.get(L_CODE);
        self.op(I64_SUB);
        self.set(L_JL);
        self.k64(CODE_DONE_SIDE);
        self.set(L_CODE);
        self.close();
    }

    fn load_set_pointer(&mut self) {
        self.get(L_CPU);
        self.k64(XFER_OFF);
        self.op(I64_ADD);
        self.get(L_NPC);
        self.k64(SET_SHIFT_LEFT);
        self.op(I64_SHL);
        self.get(L_NPC);
        self.k64(SET_SHIFT_RIGHT);
        self.op(I64_SHR_U);
        self.op(I64_XOR);
        self.k64(SET_BYTE_MASK);
        self.op(I64_AND);
        self.op(I64_ADD);
        self.set(L_E);
    }

    fn probe_transfers(&mut self, leave: u32) {
        self.load_set_pointer();
        let hit = self.open_label();
        self.get(L_E);
        self.addr();
        self.mem(I64_LOAD, QWORD_ALIGNMENT, FIRST_WAY_OFF);
        self.get(L_NPC);
        self.op(I64_EQ);
        self.open(IF, VOID_T);
        self.get(L_E);
        self.addr();
        self.mem(I64_LOAD, QWORD_ALIGNMENT, FIRST_WAY_OFF + XFER_INFO_OFF);
        self.set(L_TARGET);
        self.branch_to(BR, hit);
        self.close();
        self.get(L_E);
        self.addr();
        self.mem(I64_LOAD, QWORD_ALIGNMENT, XFER_WAY_BYTES);
        self.get(L_NPC);
        self.op(I64_NE);
        self.branch_to(BR_IF, leave);
        self.get(L_E);
        self.addr();
        self.mem(I64_LOAD, QWORD_ALIGNMENT, XFER_WAY_BYTES + XFER_INFO_OFF);
        self.set(L_TARGET);
        self.close();
    }

    fn require_current_generation(&mut self, leave: u32) {
        self.get(L_TARGET);
        self.get(L_CPU);
        self.addr();
        self.mem(I64_LOAD, QWORD_ALIGNMENT, STAMP_OFF);
        self.op(I64_XOR);
        self.tee(L_TARGET);
        self.k64(GENERATION_FIELD_SHIFT);
        self.op(I64_SHR_U);
        self.op(I32_WRAP);
        self.branch_to(BR_IF, leave);
    }

    fn target_field(&mut self, shift: u64, mask: u64) {
        self.get(L_TARGET);
        self.k64(shift);
        self.op(I64_SHR_U);
        self.k64(mask);
        self.op(I64_AND);
    }

    fn target_block(&mut self) {
        self.get(L_CPU);
        self.get(L_TARGET);
        self.k64(BLOCK_OFFSET_MASK);
        self.op(I64_AND);
        self.op(I64_ADD);
    }

    fn count_growth(&mut self, leave: u32) {
        self.get(L_CPU);
        self.addr();
        self.mem(I64_LOAD32_U, WORD_ALIGNMENT, CUR_SLOT_OFF);
        self.set(L_OWN);
        self.target_field(SLOT_FIELD_SHIFT, SLOT_MASK);
        self.get(L_OWN);
        self.op(I64_NE);
        self.open(IF, VOID_T);
        self.get(L_CPU);
        self.get(L_OWN);
        self.k64(PAGE_ENTRY_SHIFT);
        self.op(I64_SHL);
        self.op(I64_ADD);
        self.addr();
        self.mem(I64_LOAD, QWORD_ALIGNMENT, JIT_PAGE_OFF);
        self.k64(0);
        self.op(I64_GE_S);
        self.open(IF, VOID_T);
        self.get(L_BLOCK);
        self.addr();
        self.mem(I64_LOAD32_U, WORD_ALIGNMENT, BLOCK_HITS_OFF);
        self.k64(ONE);
        self.op(I64_ADD);
        self.set(L_HITS);
        self.get(L_HITS);
        self.get(L_CPU);
        self.addr();
        self.mem(I64_LOAD32_U, WORD_ALIGNMENT, JIT_GROW_OFF);
        self.get(L_CPU);
        self.get(L_OWN);
        self.k64(SIZE_ENTRY_SHIFT);
        self.op(I64_SHL);
        self.op(I64_ADD);
        self.addr();
        self.mem(I64_LOAD16_U, HALF_ALIGNMENT, JIT_SIZE_OFF);
        self.k64(KIB_SHIFT);
        self.op(I64_SHR_U);
        self.set(L_OWN);
        self.k64(ONE);
        self.get(L_OWN);
        self.get(L_OWN);
        self.op(I64_EQZ);
        self.op(SELECT);
        self.op(I64_MUL);
        self.op(I64_GE_U);
        self.branch_to(BR_IF, leave);
        self.get(L_BLOCK);
        self.addr();
        self.get(L_HITS);
        self.mem(I64_STORE32, WORD_ALIGNMENT, BLOCK_HITS_OFF);
        self.close();
        self.close();
    }

    fn admit_transfer(&mut self, leave: u32) {
        self.get(L_JL);
        self.get(L_VA);
        self.op(I64_LT_U);
        self.branch_to(BR_IF, leave);
        poll(self);
        self.branch_to(BR_IF, leave);
    }

    fn count_chain_hit(&mut self) {
        self.get(L_CPU);
        self.addr();
        self.get(L_CPU);
        self.addr();
        self.mem(I64_LOAD, QWORD_ALIGNMENT, CHAIN_HITS_OFF);
        self.k64(ONE);
        self.op(I64_ADD);
        self.mem(I64_STORE, QWORD_ALIGNMENT, CHAIN_HITS_OFF);
    }

    fn transfer(&mut self, block_kept: bool) {
        self.get(L_JL);
        self.get(L_VA);
        self.op(I64_SUB);
        self.set(L_JL);
        self.get(L_CPU);
        self.addr();
        if block_kept {
            self.get(L_BLOCK);
        } else {
            self.target_block();
        }
        self.mem(I64_STORE, QWORD_ALIGNMENT, JIT_CUR_OFF);
        self.get(L_CPU);
        self.addr();
        self.target_field(SLOT_FIELD_SHIFT, SLOT_MASK);
        self.mem(I64_STORE32, WORD_ALIGNMENT, CUR_SLOT_OFF);
        if COUNTING {
            self.count_chain_hit();
        }
        self.get(L_X);
        self.get(L_CPU);
        self.get(L_IRQ);
        self.get(L_JL);
        self.get(L_TARGET);
        self.k64(INDEX_FIELD_SHIFT);
        self.op(I64_SHR_U);
        self.addr();
        self.op(RETURN_CALL_INDIRECT);
        self.uleb(INDIRECT_TYPE);
        self.uleb(INDIRECT_TABLE);
    }

    pub fn chain_out(&mut self, exit: ChainExit) {
        if let Some(ninsn) = exit.side_ninsn {
            self.refund_side_exit(ninsn);
        }
        self.get(L_CODE);
        self.k64(CODE_DONE);
        self.op(I64_SUB);
        self.k64(CHAINED_CODES);
        self.op(I64_LT_U);
        self.open(IF, VOID_T);
        let leave = self.open_label();
        self.probe_transfers(leave);
        self.require_current_generation(leave);
        self.target_field(NINSN_FIELD_SHIFT, NINSN_MASK);
        self.set(L_VA);
        self.admit_transfer(leave);
        if exit.can_grow {
            self.target_block();
            self.set(L_BLOCK);
            self.count_growth(leave);
        }
        self.transfer(exit.can_grow);
        self.close();
        self.close();
    }
}
