use host_core::{MIB, PAGE_BYTES};
use wasmtime::{Engine, Extern, Memory, MemoryType, SharedMemory, Store};

use crate::abi::GuestMemory;
use crate::state::HostState;
use crate::vm::error::VmError;

pub struct Ram {
    pub memory: Extern,
    pub guest: GuestMemory,
    pub shared: bool,
}

fn pages(memory_mib: u32) -> Result<u32, VmError> {
    u32::try_from(u64::from(memory_mib) * MIB / PAGE_BYTES)
        .map_err(|_| VmError::Wasm(format!("{memory_mib} MiB is more than a wasm memory can hold")))
}

pub fn allocate(
    engine: &Engine,
    store: &mut Store<HostState>,
    memory_mib: u32,
    shared: bool,
) -> Result<Ram, VmError> {
    let count = pages(memory_mib)?;
    if shared {
        let memory = SharedMemory::new(engine, MemoryType::shared(count, count)?)?;
        let guest = GuestMemory::of_shared(&memory)?;
        return Ok(Ram { memory: Extern::SharedMemory(memory), guest, shared });
    }
    let memory = Memory::new(&mut *store, MemoryType::new(count, Some(count))?)?;
    let guest = GuestMemory::of_memory(memory, &*store)?;
    Ok(Ram { memory: Extern::Memory(memory), guest, shared })
}
