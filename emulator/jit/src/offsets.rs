use core::mem::size_of;

use kwemu_mmu::types::{Block, REGION_MEMBERS, Tlb, XTlb};
use kwemu_state::layout::production::cpu::offset::PRIV;
use kwemu_state::layout::production::cpu_private::offset::{
    A64, BLOCKS, CHAIN, COUNTERS, JIT, MARKS, TLB_R, TLB_W, TLB_X,
};
use kwemu_state::layout::production::{
    a64_private, block, block_state, chain, counters, jit_state, registers, tlb::SIZE as TLB_ENTRY_BYTES,
    tlb::offset::ADD as TLB_ADD, transfer, x_tlb,
};
use kwemu_state::layout::values::{DTLB_ENTRIES, EXEC_TLB_SETS};

const TLB_INDEX_SCALE_SHIFT: u32 = TLB_ENTRY_BYTES.trailing_zeros();

pub const TLB_R_OFF: u64 = (PRIV + TLB_R) as u64;
pub const TLB_W_OFF: u64 = (PRIV + TLB_W) as u64;
pub const TLB_ADD_OFF: u64 = TLB_ADD as u64;
pub const DTLB_MASK: u64 = ((DTLB_ENTRIES - 1) as u64) << TLB_INDEX_SCALE_SHIFT;
pub const BLOCKS_OFF: u64 = (PRIV + BLOCKS) as u64;
pub const BLOCK_BYTES: u64 = block::SIZE as u64;
pub const BLOCK_OP_OFF: u64 = block::offset::OP as u64;
pub const BLOCK_TGEN_OFF: u64 = block::offset::TGEN as u64;
pub const BLOCK_STATE_OFF: u64 = (block::offset::JX + block_state::offset::ST) as u64;
pub const JIT_CUR_OFF: u64 = (PRIV + JIT + jit_state::offset::CUR) as u64;
pub const TLB_X_OFF: u64 = (PRIV + TLB_X) as u64;
pub const XTLB_BYTES: u64 = x_tlb::SIZE as u64;
pub const XTLB_GEN_OFF: u64 = x_tlb::offset::GEN as u64;
const XTLB_WAYS_COUNT: usize = 2;
pub const XTLB_WAYS: u64 = XTLB_WAYS_COUNT as u64;
pub const XTLB_SETS: u64 = EXEC_TLB_SETS as u64;
pub const XTLB_SET_SHIFT: u64 = (XTLB_WAYS_COUNT * x_tlb::SIZE).trailing_zeros() as u64;
pub const BLOCK_HITS_OFF: u64 = (block::offset::JX + block_state::offset::HITS) as u64;
pub const JIT_PAGE_OFF: u64 = (PRIV + JIT + jit_state::offset::PAGE) as u64;
pub const JIT_SIZE_OFF: u64 = (PRIV + JIT + jit_state::offset::SIZE) as u64;
pub const JIT_GROW_OFF: u64 = (PRIV + JIT + jit_state::offset::GROW_THRESHOLD) as u64;
pub const PAGE_ENTRY_SHIFT: u64 = size_of::<u64>().trailing_zeros() as u64;
pub const SIZE_ENTRY_SHIFT: u64 = size_of::<u16>().trailing_zeros() as u64;
pub const XFER_OFF: u64 = (PRIV + CHAIN + chain::offset::SETS) as u64;
pub const XFER_INFO_OFF: u64 = transfer::offset::INFO as u64;
pub const XFER_WAY_BYTES: u64 = transfer::SIZE as u64;
pub const CUR_SLOT_OFF: u64 = (PRIV + CHAIN + chain::offset::CUR_SLOT) as u64;
pub const STAMP_OFF: u64 = (PRIV + CHAIN + chain::offset::STAMP) as u64;
pub const CHAIN_HITS_OFF: u64 = (PRIV + COUNTERS + counters::offset::CHAIN_HITS) as u64;
pub const JIT_MEMBERS_OFF: u64 = (PRIV + JIT + jit_state::offset::MEMBERS) as u64;
pub const JIT_MEMBER_OP_OFF: u64 = (PRIV + JIT + jit_state::offset::MEMBER_OP) as u64;
pub const MEMBER_ENTRY_BYTES: u64 = size_of::<u16>() as u64;
pub const OP_ENTRY_BYTES: u64 = size_of::<u32>() as u64;
pub const MEMBER_ROW_SHIFT: u64 = (REGION_MEMBERS * size_of::<u16>()).trailing_zeros() as u64;
pub const OP_ROW_SHIFT: u64 = (REGION_MEMBERS * size_of::<u32>()).trailing_zeros() as u64;
pub const BLOCK_BIAS: u64 = BLOCKS_OFF - BLOCK_BYTES;
pub const FPCR_OFF: u64 = registers::offset::FPCR as u64;
pub const FPSR_OFF: u64 = registers::offset::FPSR as u64;
pub const EPOCH_PTR_OFF: u64 = (PRIV + A64 + a64_private::offset::EPOCH_PTR) as u64;
pub const SEEN_EPOCH_OFF: u64 = (PRIV + A64 + a64_private::offset::SEEN_EPOCH) as u64;

const _: () = {
    assert!(size_of::<Tlb>() == TLB_ENTRY_BYTES);
    assert!(DTLB_ENTRIES.is_power_of_two());
    assert!(TLB_W - TLB_R == DTLB_ENTRIES * TLB_ENTRY_BYTES);
    assert!(size_of::<Block>() == block::SIZE);
    assert!(size_of::<XTlb>() == x_tlb::SIZE);
    assert!(MARKS - TLB_X == EXEC_TLB_SETS * XTLB_WAYS_COUNT * x_tlb::SIZE);
    assert!((XTLB_WAYS_COUNT * x_tlb::SIZE).is_power_of_two());
    assert!(EXEC_TLB_SETS.is_power_of_two());
    assert!(REGION_MEMBERS.is_power_of_two());
};
