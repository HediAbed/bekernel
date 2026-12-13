#![no_std]

#[cfg(any(test, feature = "testing"))]
extern crate std;

pub mod abi;
pub mod access;
pub mod arena;
pub mod atomic;
pub mod counting;
pub mod fast;
pub mod heat;
pub mod hooks;
pub mod host;
pub mod marks;
pub mod raw;
pub mod table;
pub mod transfer;
pub mod types;
pub mod walk;

#[cfg(any(test, feature = "testing"))]
pub mod testing;

pub use atomic::AtomicOp;
pub use hooks::{BlockHooks, CompiledCode, LookupError, NoJit, Release};
pub use host::{Host, Rmw, Scalar};
pub use marks::{CodeStore, Scan, chunk_mask};
pub use types::{
    AesTab, Block, BlockState, BlockTable, Chain, ClearCause, Counters, Cpu, CpuHead, CpuTail, Event,
    JitState, Mark, MemFront, ModuleReturn, OpArena, Slot, Stat, Stats, Tlb, Transfer, XTlb,
};
pub use walk::{Mmu, PageFault};
