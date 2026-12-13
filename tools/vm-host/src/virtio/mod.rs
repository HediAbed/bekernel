mod memory;

pub use memory::VirtioMemory;

pub type VirtioBus = host_core::VirtioBus<VirtioMemory>;
