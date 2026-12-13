use core::mem::{align_of, offset_of, size_of};
use core::sync::atomic::AtomicU32;

use kwemu_state::layout::production as spec;
use kwemu_state::layout::values;
use kwemu_state::{A64Private, Hart};

use crate::counting::COUNTING;

pub const DTLB_ENTRIES: usize = values::DTLB_ENTRIES;
pub const XTLB_ENTRIES: usize = values::EXEC_TLB_SETS * XTLB_WAYS;
pub const XTLB_WAYS: usize = 2;
pub const MARK_ENTRIES: usize = values::MARKS;
pub const BLOCK_ENTRIES: usize = values::BLOCKS;
pub const BLOCK_SETS: usize = values::BLOCK_SETS;
pub const BLOCK_WAYS: usize = 4;
pub const TRANSFER_SETS: usize = values::TRANSFER_SETS;
pub const TRANSFER_WAYS: usize = 2;
pub const TRANSFER_PAGES: usize = values::TRANSFER_PAGES;
pub const OP_SLOTS: usize = values::OP_SLOTS;
pub const POOL_ENTRIES: usize = values::NPOOL;
pub const REGION_MEMBERS: usize = values::MAX_MEMBERS;
pub const MODULE_BUFFER_BYTES: usize = values::BUF_SIZE;
pub const OP_COUNTERS: usize = values::MAX_OPS;
pub const AES_TABLE_ENTRIES: usize = 256;
pub const RETURN_CLASSES: usize = 4;
pub const GENERIC_GROUPS: usize = 10;
pub const CLEAR_CAUSES: usize = 11;
const SCALAR_COUNTERS: usize = 11;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Event {
    pub kind: u32,
    pub access: u32,
    pub addr: u64,
    pub insn: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Tlb {
    pub tag: u64,
    pub add: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct XTlb {
    pub tag: u64,
    pub add: u64,
    pub generation: u64,
    pub flags: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Mark {
    pub key: u64,
    pub mask: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Transfer {
    pub pc: u64,
    pub info: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Slot {
    pub lo: u64,
    pub hi: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct BlockState {
    pub st: u32,
    pub hits: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Block {
    pub pc: u64,
    pub tgen: u64,
    pub host: u64,
    pub end_pc: u64,
    pub op: u32,
    pub n: u16,
    pub ninsn: u16,
    pub mask: u64,
    pub jx: BlockState,
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct AesTab {
    pub te: [u32; AES_TABLE_ENTRIES],
    pub td: [u32; AES_TABLE_ENTRIES],
    pub im: [u32; AES_TABLE_ENTRIES],
    pub s: [u8; AES_TABLE_ENTRIES],
    pub is: [u8; AES_TABLE_ENTRIES],
    pub mc: [u32; AES_TABLE_ENTRIES],
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct JitState {
    pub caps: u32,
    pub threshold: u32,
    pub zero: u32,
    pub last_stub: u32,
    pub hand: u32,
    pub max_bytes: u32,
    pub region_max: u32,
    pub grow_threshold: u32,
    pub cur: u64,
    pub grows: u64,
    pub exit_grows: u64,
    pub members_total: u64,
    pub compiles: u64,
    pub frees: u64,
    pub entries: u64,
    pub handbacks: u64,
    pub fails: u64,
    pub shortened: u64,
    pub skips: u64,
    pub evictions: u64,
    pub owner: [u32; POOL_ENTRIES],
    pub members: [[u16; REGION_MEMBERS]; POOL_ENTRIES],
    pub member_op: [[u32; REGION_MEMBERS]; POOL_ENTRIES],
    pub page: [u64; POOL_ENTRIES],
    pub size: [u16; POOL_ENTRIES],
    pub aes: AesTab,
    pub buf: [u8; MODULE_BUFFER_BYTES],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Stat {
    LookupsSlow,
    Revalidated,
    Decoded,
    Resets,
    Faults,
    Flushes,
    Straddles,
    WalksR,
    WalksW,
    WalksX,
    CodeStores,
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Stats {
    pub counters: [u64; SCALAR_COUNTERS],
    pub op_hist: [u64; OP_COUNTERS],
}

impl Stats {
    #[inline]
    pub const fn bump(&mut self, stat: Stat) {
        if COUNTING {
            self.counters[stat as usize] = self.counters[stat as usize].wrapping_add(1);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum ClearCause {
    AddressSpaceSwitch,
    FlushAll,
    FlushRange,
    RetireAll,
    CodeStore,
    InvalidateMarkedPage,
    InvalidateHeldPage,
    NurseryReset,
    TenuredReset,
    CacheReset,
    HostReset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum ModuleReturn {
    Done,
    DoneSide,
    Stop,
    Side,
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Counters {
    pub module_insns: u64,
    pub module_bytes: u64,
    pub block_evicted: u64,
    pub returns: [u64; RETURN_CLASSES],
    pub generic_group: [u64; GENERIC_GROUPS],
    pub link: u64,
    pub mem_checks: u64,
    pub mem_shared: u64,
    pub hops_direct: u64,
    pub hops_dispatched: u64,
    pub block_replaced: u64,
    pub chain_hits: u64,
    pub chain_misses: u64,
    pub set_pgd_calls: u64,
    pub retire_all_calls: u64,
}

#[derive(Debug)]
#[repr(C)]
pub struct CpuHead {
    pub phys_base: u64,
    pub pgd: u64,
    pub irq_pending: u64,
    pub budget: u64,
    pub icount: u64,
    pub ev: Event,
    pub jit_busy: AtomicU32,
    pub flush_all: AtomicU32,
}

#[derive(Debug)]
#[repr(C)]
pub struct MemFront {
    pub fault_addr: u64,
    pub fault_access: u32,
    pub smc: u32,
    pub generation: u64,
    pub ops_used: u64,
    pub nursery: u64,
    pub ten_head: u64,
    pub ten_tail: u64,
    pub ten_mask: u64,
    pub stats: Stats,
    pub tlb_r: [Tlb; DTLB_ENTRIES],
    pub tlb_w: [Tlb; DTLB_ENTRIES],
    pub tlb_x: [XTlb; XTLB_ENTRIES],
    pub marks: [Mark; MARK_ENTRIES],
}

#[derive(Debug)]
#[repr(C)]
pub struct BlockTable {
    pub blocks: [Block; BLOCK_ENTRIES],
    pub victim: [u8; BLOCK_SETS],
}

#[derive(Debug)]
#[repr(C)]
pub struct OpArena {
    pub slots: [Slot; OP_SLOTS],
}

#[derive(Debug)]
#[repr(C)]
pub struct Chain {
    pub sets: [[Transfer; TRANSFER_WAYS]; TRANSFER_SETS],
    pub cur_slot: u32,
    pub dirty: u32,
    pub stamp: u64,
    pub pages: [u8; TRANSFER_PAGES],
    pub clears: [u64; CLEAR_CAUSES],
}

#[derive(Debug)]
#[repr(C)]
pub struct CpuTail {
    pub jit: JitState,
    pub a64: A64Private,
    pub counters: Counters,
    pub chain: Chain,
}

#[derive(Debug)]
#[repr(C)]
pub struct Cpu {
    pub head: CpuHead,
    pub hart: Hart,
    pub front: MemFront,
    pub table: BlockTable,
    pub ops: OpArena,
    pub tail: CpuTail,
}

const _: () = {
    use spec::{cpu, cpu_private};

    assert!(size_of::<Event>() == spec::event::SIZE);
    assert!(align_of::<Event>() == spec::event::ALIGN);
    assert!(offset_of!(Event, kind) == spec::event::offset::KIND);
    assert!(offset_of!(Event, access) == spec::event::offset::ACCESS);
    assert!(offset_of!(Event, addr) == spec::event::offset::ADDR);
    assert!(offset_of!(Event, insn) == spec::event::offset::INSN);

    assert!(size_of::<Tlb>() == spec::tlb::SIZE);
    assert!(align_of::<Tlb>() == spec::tlb::ALIGN);
    assert!(offset_of!(Tlb, tag) == spec::tlb::offset::TAG);
    assert!(offset_of!(Tlb, add) == spec::tlb::offset::ADD);

    assert!(size_of::<XTlb>() == spec::x_tlb::SIZE);
    assert!(align_of::<XTlb>() == spec::x_tlb::ALIGN);
    assert!(offset_of!(XTlb, tag) == spec::x_tlb::offset::TAG);
    assert!(offset_of!(XTlb, add) == spec::x_tlb::offset::ADD);
    assert!(offset_of!(XTlb, generation) == spec::x_tlb::offset::GEN);
    assert!(offset_of!(XTlb, flags) == spec::x_tlb::offset::FLAGS);

    assert!(size_of::<Mark>() == spec::mark::SIZE);
    assert!(align_of::<Mark>() == spec::mark::ALIGN);
    assert!(offset_of!(Mark, key) == spec::mark::offset::KEY);
    assert!(offset_of!(Mark, mask) == spec::mark::offset::MASK);

    assert!(size_of::<Transfer>() == spec::transfer::SIZE);
    assert!(align_of::<Transfer>() == spec::transfer::ALIGN);
    assert!(offset_of!(Transfer, pc) == spec::transfer::offset::PC);
    assert!(offset_of!(Transfer, info) == spec::transfer::offset::INFO);

    assert!(size_of::<Chain>() == spec::chain::SIZE);
    assert!(align_of::<Chain>() == spec::chain::ALIGN);
    assert!(offset_of!(Chain, sets) == spec::chain::offset::SETS);
    assert!(offset_of!(Chain, cur_slot) == spec::chain::offset::CUR_SLOT);
    assert!(offset_of!(Chain, dirty) == spec::chain::offset::DIRTY);
    assert!(offset_of!(Chain, stamp) == spec::chain::offset::STAMP);
    assert!(offset_of!(Chain, pages) == spec::chain::offset::PAGES);
    assert!(offset_of!(Chain, clears) == spec::chain::offset::CLEARS);

    assert!(size_of::<Slot>() == spec::slot::SIZE);
    assert!(align_of::<Slot>() == spec::slot::ALIGN);
    assert!(offset_of!(Slot, lo) == spec::slot::offset::LO);
    assert!(offset_of!(Slot, hi) == spec::slot::offset::HI);

    assert!(size_of::<BlockState>() == spec::block_state::SIZE);
    assert!(align_of::<BlockState>() == spec::block_state::ALIGN);
    assert!(offset_of!(BlockState, st) == spec::block_state::offset::ST);
    assert!(offset_of!(BlockState, hits) == spec::block_state::offset::HITS);

    assert!(size_of::<Block>() == spec::block::SIZE);
    assert!(align_of::<Block>() == spec::block::ALIGN);
    assert!(offset_of!(Block, pc) == spec::block::offset::PC);
    assert!(offset_of!(Block, tgen) == spec::block::offset::TGEN);
    assert!(offset_of!(Block, host) == spec::block::offset::HOST);
    assert!(offset_of!(Block, end_pc) == spec::block::offset::END_PC);
    assert!(offset_of!(Block, op) == spec::block::offset::OP);
    assert!(offset_of!(Block, n) == spec::block::offset::N);
    assert!(offset_of!(Block, ninsn) == spec::block::offset::NINSN);
    assert!(offset_of!(Block, mask) == spec::block::offset::MASK);
    assert!(offset_of!(Block, jx) == spec::block::offset::JX);

    assert!(size_of::<AesTab>() == spec::aes_tab::SIZE);
    assert!(align_of::<AesTab>() == spec::aes_tab::ALIGN);
    assert!(offset_of!(AesTab, te) == spec::aes_tab::offset::TE);
    assert!(offset_of!(AesTab, td) == spec::aes_tab::offset::TD);
    assert!(offset_of!(AesTab, im) == spec::aes_tab::offset::IM);
    assert!(offset_of!(AesTab, s) == spec::aes_tab::offset::S);
    assert!(offset_of!(AesTab, is) == spec::aes_tab::offset::IS);
    assert!(offset_of!(AesTab, mc) == spec::aes_tab::offset::MC);

    assert!(size_of::<JitState>() == spec::jit_state::SIZE);
    assert!(align_of::<JitState>() == spec::jit_state::ALIGN);
    assert!(offset_of!(JitState, caps) == spec::jit_state::offset::CAPS);
    assert!(offset_of!(JitState, threshold) == spec::jit_state::offset::THRESHOLD);
    assert!(offset_of!(JitState, zero) == spec::jit_state::offset::ZERO);
    assert!(offset_of!(JitState, last_stub) == spec::jit_state::offset::LAST_STUB);
    assert!(offset_of!(JitState, hand) == spec::jit_state::offset::HAND);
    assert!(offset_of!(JitState, max_bytes) == spec::jit_state::offset::MAX_BYTES);
    assert!(offset_of!(JitState, region_max) == spec::jit_state::offset::REGION_MAX);
    assert!(offset_of!(JitState, grow_threshold) == spec::jit_state::offset::GROW_THRESHOLD);
    assert!(offset_of!(JitState, cur) == spec::jit_state::offset::CUR);
    assert!(offset_of!(JitState, grows) == spec::jit_state::offset::GROWS);
    assert!(offset_of!(JitState, exit_grows) == spec::jit_state::offset::EXIT_GROWS);
    assert!(offset_of!(JitState, members_total) == spec::jit_state::offset::MEMBERS_TOTAL);
    assert!(offset_of!(JitState, compiles) == spec::jit_state::offset::COMPILES);
    assert!(offset_of!(JitState, frees) == spec::jit_state::offset::FREES);
    assert!(offset_of!(JitState, entries) == spec::jit_state::offset::ENTRIES);
    assert!(offset_of!(JitState, handbacks) == spec::jit_state::offset::HANDBACKS);
    assert!(offset_of!(JitState, fails) == spec::jit_state::offset::FAILS);
    assert!(offset_of!(JitState, shortened) == spec::jit_state::offset::SHORTENED);
    assert!(offset_of!(JitState, skips) == spec::jit_state::offset::SKIPS);
    assert!(offset_of!(JitState, evictions) == spec::jit_state::offset::EVICTIONS);
    assert!(offset_of!(JitState, owner) == spec::jit_state::offset::OWNER);
    assert!(offset_of!(JitState, members) == spec::jit_state::offset::MEMBERS);
    assert!(offset_of!(JitState, member_op) == spec::jit_state::offset::MEMBER_OP);
    assert!(offset_of!(JitState, page) == spec::jit_state::offset::PAGE);
    assert!(offset_of!(JitState, size) == spec::jit_state::offset::SIZE);
    assert!(offset_of!(JitState, aes) == spec::jit_state::offset::AES);
    assert!(offset_of!(JitState, buf) == spec::jit_state::offset::BUF);

    assert!(size_of::<Stats>() == spec::stats::SIZE);
    assert!(align_of::<Stats>() == spec::stats::ALIGN);
    assert!(offset_of!(Stats, counters) == spec::stats::offset::LOOKUPS_SLOW);
    assert!(offset_of!(Stats, op_hist) == spec::stats::offset::OP_HIST);
    assert!(SCALAR_COUNTERS * size_of::<u64>() == spec::stats::offset::OP_HIST);
    assert!(Stat::LookupsSlow as usize * size_of::<u64>() == spec::stats::offset::LOOKUPS_SLOW);
    assert!(Stat::Revalidated as usize * size_of::<u64>() == spec::stats::offset::REVALIDATED);
    assert!(Stat::Decoded as usize * size_of::<u64>() == spec::stats::offset::DECODED);
    assert!(Stat::Resets as usize * size_of::<u64>() == spec::stats::offset::RESETS);
    assert!(Stat::Faults as usize * size_of::<u64>() == spec::stats::offset::FAULTS);
    assert!(Stat::Flushes as usize * size_of::<u64>() == spec::stats::offset::FLUSHES);
    assert!(Stat::Straddles as usize * size_of::<u64>() == spec::stats::offset::STRADDLES);
    assert!(Stat::WalksR as usize * size_of::<u64>() == spec::stats::offset::WALKS_R);
    assert!(Stat::WalksW as usize * size_of::<u64>() == spec::stats::offset::WALKS_W);
    assert!(Stat::WalksX as usize * size_of::<u64>() == spec::stats::offset::WALKS_X);
    assert!(Stat::CodeStores as usize + 1 == SCALAR_COUNTERS);
    assert!(ModuleReturn::Side as usize + 1 == RETURN_CLASSES);
    assert!(ClearCause::HostReset as usize + 1 == CLEAR_CAUSES);

    assert!(size_of::<Counters>() == spec::counters::SIZE);
    assert!(align_of::<Counters>() == spec::counters::ALIGN);
    assert!(offset_of!(Counters, module_insns) == spec::counters::offset::MODULE_INSNS);
    assert!(offset_of!(Counters, module_bytes) == spec::counters::offset::MODULE_BYTES);
    assert!(offset_of!(Counters, block_evicted) == spec::counters::offset::BLOCK_EVICTED);
    assert!(offset_of!(Counters, returns) == spec::counters::offset::RETURNS);
    assert!(offset_of!(Counters, generic_group) == spec::counters::offset::GENERIC_GROUP);
    assert!(offset_of!(Counters, link) == spec::counters::offset::LINK);
    assert!(offset_of!(Counters, mem_checks) == spec::counters::offset::MEM_CHECKS);
    assert!(offset_of!(Counters, mem_shared) == spec::counters::offset::MEM_SHARED);
    assert!(offset_of!(Counters, hops_direct) == spec::counters::offset::HOPS_DIRECT);
    assert!(offset_of!(Counters, hops_dispatched) == spec::counters::offset::HOPS_DISPATCHED);
    assert!(offset_of!(Counters, block_replaced) == spec::counters::offset::BLOCK_REPLACED);
    assert!(offset_of!(Counters, chain_hits) == spec::counters::offset::CHAIN_HITS);
    assert!(offset_of!(Counters, chain_misses) == spec::counters::offset::CHAIN_MISSES);
    assert!(offset_of!(Counters, set_pgd_calls) == spec::counters::offset::SET_PGD_CALLS);
    assert!(offset_of!(Counters, retire_all_calls) == spec::counters::offset::RETIRE_ALL_CALLS);

    assert!(size_of::<CpuHead>() == cpu::offset::PRIV);
    assert!(align_of::<CpuHead>() == cpu::ALIGN);
    assert!(offset_of!(CpuHead, phys_base) == cpu::offset::PHYS_BASE);
    assert!(offset_of!(CpuHead, pgd) == cpu::offset::PGD);
    assert!(offset_of!(CpuHead, irq_pending) == cpu::offset::IRQ_PENDING);
    assert!(offset_of!(CpuHead, budget) == cpu::offset::BUDGET);
    assert!(offset_of!(CpuHead, icount) == cpu::offset::ICOUNT);
    assert!(offset_of!(CpuHead, ev) == cpu::offset::EV);
    assert!(offset_of!(CpuHead, jit_busy) == cpu::offset::JIT_BUSY);
    assert!(offset_of!(CpuHead, flush_all) == cpu::offset::FLUSH_ALL);

    assert!(size_of::<Hart>() == spec::hart::SIZE);
    assert!(offset_of!(Cpu, head) == 0);
    assert!(offset_of!(Cpu, hart) == cpu::offset::PRIV + cpu_private::offset::HART);
    assert!(offset_of!(Cpu, front) == cpu::offset::PRIV + cpu_private::offset::HART + spec::hart::SIZE);
    assert!(offset_of!(Cpu, front) == cpu::offset::PRIV + cpu_private::offset::FAULT_ADDR);
    assert!(offset_of!(MemFront, fault_addr) == 0);
    assert!(
        offset_of!(MemFront, fault_access)
            == cpu_private::offset::FAULT_ACCESS - cpu_private::offset::FAULT_ADDR
    );
    assert!(offset_of!(MemFront, smc) == cpu_private::offset::SMC - cpu_private::offset::FAULT_ADDR);
    assert!(offset_of!(MemFront, generation) == cpu_private::offset::GEN - cpu_private::offset::FAULT_ADDR);
    assert!(
        offset_of!(MemFront, ops_used) == cpu_private::offset::OPS_USED - cpu_private::offset::FAULT_ADDR
    );
    assert!(offset_of!(MemFront, nursery) == cpu_private::offset::NURSERY - cpu_private::offset::FAULT_ADDR);
    assert!(
        offset_of!(MemFront, ten_head) == cpu_private::offset::TEN_HEAD - cpu_private::offset::FAULT_ADDR
    );
    assert!(
        offset_of!(MemFront, ten_tail) == cpu_private::offset::TEN_TAIL - cpu_private::offset::FAULT_ADDR
    );
    assert!(
        offset_of!(MemFront, ten_mask) == cpu_private::offset::TEN_MASK - cpu_private::offset::FAULT_ADDR
    );
    assert!(offset_of!(MemFront, stats) == cpu_private::offset::STATS - cpu_private::offset::FAULT_ADDR);
    assert!(offset_of!(MemFront, tlb_r) == cpu_private::offset::TLB_R - cpu_private::offset::FAULT_ADDR);
    assert!(offset_of!(MemFront, tlb_w) == cpu_private::offset::TLB_W - cpu_private::offset::FAULT_ADDR);
    assert!(offset_of!(MemFront, tlb_x) == cpu_private::offset::TLB_X - cpu_private::offset::FAULT_ADDR);
    assert!(offset_of!(MemFront, marks) == cpu_private::offset::MARKS - cpu_private::offset::FAULT_ADDR);
    assert!(size_of::<MemFront>() == cpu_private::offset::BLOCKS - cpu_private::offset::FAULT_ADDR);
    assert!(offset_of!(Cpu, table) == cpu::offset::PRIV + cpu_private::offset::BLOCKS);
    assert!(offset_of!(BlockTable, victim) == cpu_private::offset::VICTIM - cpu_private::offset::BLOCKS);
    assert!(size_of::<BlockTable>() == cpu_private::offset::OPS - cpu_private::offset::BLOCKS);
    assert!(offset_of!(Cpu, ops) == cpu::offset::PRIV + cpu_private::offset::OPS);
    assert!(size_of::<OpArena>() == cpu_private::offset::JIT - cpu_private::offset::OPS);
    assert!(offset_of!(Cpu, tail) == cpu::offset::PRIV + cpu_private::offset::JIT);
    assert!(offset_of!(CpuTail, a64) == cpu_private::offset::A64 - cpu_private::offset::JIT);
    assert!(offset_of!(CpuTail, counters) == cpu_private::offset::COUNTERS - cpu_private::offset::JIT);
    assert!(offset_of!(CpuTail, chain) == cpu_private::offset::CHAIN - cpu_private::offset::JIT);
    assert!(size_of::<A64Private>() == spec::a64_private::SIZE);
    assert!(size_of::<CpuTail>() == spec::cpu_private::SIZE - cpu_private::offset::JIT);

    assert!(size_of::<Cpu>() == spec::cpu::SIZE);
    assert!(align_of::<Cpu>() == spec::cpu::ALIGN);
    assert!(size_of::<Cpu>() <= values::CPU_SIZE_LIMIT);
    assert!(cpu::SIZE == cpu::offset::PRIV + cpu_private::SIZE);
};
