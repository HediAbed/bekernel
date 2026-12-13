use std::cell::RefCell;
use std::rc::Rc;

use kwemu_interp::coherence::EpochCell;
use kwemu_mmu::Cpu;
use kwemu_mmu::abi::boxed_cpu;
use kwemu_state::Registers;
use wasmtime::{Engine, Result};

use crate::abi::{Arena, Parts, new_engine};
use crate::caps::Caps;
use crate::layout::{PAGE_BYTES, RAM_BYTES};
use crate::platform::{ExecPlatform, Executor};
use crate::wasm::WasmSide;

const INSTANCE_LIMIT: usize = 8000;

#[derive(Debug)]
pub struct NativeWorld {
    cpu: Box<Cpu>,
    regs: Box<Registers>,
    ram: Vec<u8>,
    ram_start: usize,
    epoch: Box<EpochCell>,
}

fn page_padding(ram: &[u8]) -> usize {
    ram.as_ptr().align_offset(PAGE_BYTES)
}

impl NativeWorld {
    #[must_use]
    pub fn new() -> Self {
        let ram = vec![0; RAM_BYTES + PAGE_BYTES];
        Self {
            cpu: boxed_cpu(),
            regs: Box::new(Registers::ZERO),
            ram_start: page_padding(&ram),
            ram,
            epoch: Box::new(EpochCell::new()),
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    pub fn parts(&mut self) -> Parts<'_> {
        let ram = &mut self.ram[self.ram_start..self.ram_start + RAM_BYTES];
        Parts { cpu: &mut self.cpu, regs: &mut self.regs, ram, epoch: &self.epoch }
    }
}

impl Default for NativeWorld {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug)]
pub struct WasmWorld {
    engine: Engine,
    side: Rc<RefCell<WasmSide>>,
    arena: Arena,
    caps: Caps,
}

impl WasmWorld {
    pub fn new(engine: &Engine, caps: Caps) -> Result<Self> {
        let (side, arena) = WasmSide::new(engine, caps)?;
        Ok(Self { engine: engine.clone(), side: Rc::new(RefCell::new(side)), arena, caps })
    }

    #[must_use]
    pub const fn caps(&self) -> Caps {
        self.caps
    }

    pub fn reset(&mut self) -> Result<()> {
        if self.side.borrow().compiled_modules() >= INSTANCE_LIMIT {
            let (side, arena) = WasmSide::new(&self.engine, self.caps)?;
            (self.side, self.arena) = (Rc::new(RefCell::new(side)), arena);
        }
        self.side.borrow_mut().clear_slots();
        self.arena.clear();
        self.arena.parts().ram.fill(0);
        Ok(())
    }

    pub fn parts(&mut self) -> Parts<'_> {
        self.arena.parts()
    }

    #[must_use]
    pub fn executor(&self) -> Executor {
        Executor::new(ExecPlatform::new(Rc::clone(&self.side), self.caps.bits()))
    }
}

pub fn engine() -> Result<Engine> {
    new_engine()
}
