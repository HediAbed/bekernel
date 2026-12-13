#![allow(unsafe_code)]

use std::alloc::{Layout, alloc_zeroed, dealloc};
use std::ptr::{self, NonNull};
use std::sync::Arc;

use kwemu_interp::coherence::EpochCell;
use kwemu_mmu::Cpu;
use kwemu_state::Registers;
use wasmtime::{Config, Engine, LinearMemory, MemoryCreator, MemoryRequest, OptLevel, Result, Strategy};

use crate::layout::{CPU_OFFSET, EPOCH_OFFSET, RAM_BYTES, RAM_OFFSET, REGISTERS_OFFSET};

const MODULE_ADDRESS_SPACE: usize = 1 << 32;

struct AlignedMemory {
    base: NonNull<u8>,
    layout: Layout,
    size: usize,
}

unsafe impl Send for AlignedMemory {}
unsafe impl Sync for AlignedMemory {}

unsafe impl LinearMemory for AlignedMemory {
    fn byte_size(&self) -> usize {
        self.size
    }

    fn byte_capacity(&self) -> usize {
        self.size
    }

    fn grow_to(&mut self, new_size: usize) -> Result<()> {
        wasmtime::bail!("the executor memory is fixed at {} bytes, growth to {new_size} refused", self.size)
    }

    fn as_ptr(&self) -> *mut u8 {
        self.base.as_ptr()
    }
}

impl Drop for AlignedMemory {
    fn drop(&mut self) {
        unsafe { dealloc(self.base.as_ptr(), self.layout) }
    }
}

struct AlignedCreator;

unsafe impl MemoryCreator for AlignedCreator {
    fn new_memory(&self, request: &MemoryRequest<'_>) -> Result<Box<dyn LinearMemory>> {
        let size = request.minimum();
        let layout = Layout::from_size_align(size, MODULE_ADDRESS_SPACE)?;
        let base = NonNull::new(unsafe { alloc_zeroed(layout) })
            .ok_or_else(|| wasmtime::format_err!("no {size} bytes aligned to 4 GiB"))?;
        Ok(Box::new(AlignedMemory { base, layout, size }))
    }
}

pub fn new_engine() -> Result<Engine> {
    let mut config = Config::new();
    config.strategy(Strategy::Cranelift).cranelift_opt_level(OptLevel::None);
    config.wasm_threads(true).shared_memory(true).parallel_compilation(false);
    config.with_host_memory(Arc::new(AlignedCreator));
    Engine::new(&config)
}

#[derive(Clone, Copy, Debug)]
pub struct Arena {
    base: usize,
}

#[derive(Debug)]
pub struct Parts<'a> {
    pub cpu: &'a mut Cpu,
    pub regs: &'a mut Registers,
    pub ram: &'a mut [u8],
    pub epoch: &'a EpochCell,
}

impl Arena {
    #[must_use]
    pub fn of(base: *mut u8) -> Self {
        Self { base: base.expose_provenance() }
    }

    #[must_use]
    pub fn address_of(self, offset: usize) -> u64 {
        (self.base + offset) as u64
    }

    #[must_use]
    pub fn parts(&mut self) -> Parts<'_> {
        let base = self.base;
        unsafe {
            Parts {
                cpu: &mut *ptr::with_exposed_provenance_mut::<Cpu>(base + CPU_OFFSET),
                regs: &mut *ptr::with_exposed_provenance_mut::<Registers>(base + REGISTERS_OFFSET),
                ram: std::slice::from_raw_parts_mut(
                    ptr::with_exposed_provenance_mut::<u8>(base + RAM_OFFSET),
                    RAM_BYTES,
                ),
                epoch: &*ptr::with_exposed_provenance::<EpochCell>(base + EPOCH_OFFSET),
            }
        }
    }

    pub fn clear(&mut self) {
        let cpu = ptr::with_exposed_provenance_mut::<u8>(self.base + CPU_OFFSET);
        unsafe { ptr::write_bytes(cpu, 0, size_of::<Cpu>()) };
    }
}

#[must_use]
pub fn epoch_at<'a>(base: usize) -> &'a EpochCell {
    unsafe { &*ptr::with_exposed_provenance::<EpochCell>(base + EPOCH_OFFSET) }
}

#[must_use]
pub fn cpu_and_registers<'a>(cpu: u64, registers: u64) -> (&'a mut Cpu, &'a mut Registers) {
    unsafe {
        (
            &mut *ptr::with_exposed_provenance_mut::<Cpu>(address(cpu)),
            &mut *ptr::with_exposed_provenance_mut::<Registers>(address(registers)),
        )
    }
}

#[expect(clippy::cast_possible_truncation, reason = "the executor runs where an address is a pointer")]
const fn address(value: u64) -> usize {
    value as usize
}

#[must_use]
pub fn address_of<T>(value: &mut T) -> u64 {
    ptr::from_mut(value).expose_provenance() as u64
}
