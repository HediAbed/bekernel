use std::collections::{BTreeMap, HashMap};
use std::fmt;

use kwemu_mmu::types::POOL_ENTRIES;
use wasmtime::{
    Engine, Extern, Func, Instance, Module, Ref, RefType, Result, Store, Table, TableType, TypedFunc,
};

use crate::abi::{Arena, cpu_and_registers, epoch_at};
use crate::caps::Caps;
use crate::guest::{FlatGuest, generic_call};
use crate::layout::MEMORY_PAGES;
use kwemu_mmu::NoJit;

pub const GENERIC_SLOT: u32 = 0;
pub const FIRST_SLOT: u32 = 1;
#[expect(clippy::cast_possible_truncation, reason = "the pool has a few hundred entries")]
const TABLE_SLOTS: u32 = FIRST_SLOT + POOL_ENTRIES as u32;
const ENTRY_EXPORT: &str = "f";
const MEMORY_EXPORT: &str = "m";
const IMPORT_MEMORY: &str = "memory";
const IMPORT_TABLE: &str = "table";
const WASM_HEADER: [u8; 8] = [0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
const MEMORY_SECTION: u8 = 0x05;
const EXPORT_SECTION: u8 = 0x07;
const LIMITS_WITH_MAXIMUM: u8 = 0x01;
const LIMITS_SHARED: u8 = 0x02;
const EXPORT_COUNT: u8 = 1;
const MEMORY_EXPORT_KIND: u8 = 0x02;
const MEMORY_COUNT: u8 = 1;
const FIRST_MEMORY_INDEX: u8 = 0;
const LEB_PAYLOAD_BITS: u32 = 7;
const LEB_PAYLOAD_MASK: u32 = (1 << LEB_PAYLOAD_BITS) - 1;
const LEB_MORE: u8 = 0x80;
const FAILURES_BEFORE_ABORT: usize = 64;

pub type ModuleFunc = TypedFunc<(i64, i64, i64, i64), i64>;

fn uleb(mut value: u32, out: &mut Vec<u8>) {
    loop {
        let low = kwemu_state::field::low_byte(value & LEB_PAYLOAD_MASK);
        value >>= LEB_PAYLOAD_BITS;
        if value == 0 {
            out.push(low);
            return;
        }
        out.push(low | LEB_MORE);
    }
}

fn section(id: u8, payload: &[u8], out: &mut Vec<u8>) {
    out.push(id);
    uleb(u32::try_from(payload.len()).unwrap_or_default(), out);
    out.extend_from_slice(payload);
}

fn memory_module(shared: bool) -> Vec<u8> {
    let flags = LIMITS_WITH_MAXIMUM | if shared { LIMITS_SHARED } else { 0 };
    let mut memory = vec![MEMORY_COUNT, flags];
    uleb(MEMORY_PAGES, &mut memory);
    uleb(MEMORY_PAGES, &mut memory);
    let name = MEMORY_EXPORT.as_bytes();
    let mut exports =
        vec![EXPORT_COUNT, kwemu_state::field::low_byte(u32::try_from(name.len()).unwrap_or_default())];
    exports.extend_from_slice(name);
    exports.extend_from_slice(&[MEMORY_EXPORT_KIND, FIRST_MEMORY_INDEX]);
    let mut module = WASM_HEADER.to_vec();
    section(MEMORY_SECTION, &memory, &mut module);
    section(EXPORT_SECTION, &exports, &mut module);
    module
}

#[derive(Debug, Default)]
pub struct Observed {
    pub retired: u64,
    pub handbacks: BTreeMap<String, u64>,
    pub translated: BTreeMap<String, u64>,
}

pub struct WasmSide {
    engine: Engine,
    store: Store<()>,
    memory: Extern,
    table: Table,
    modules: HashMap<Vec<u8>, ModuleFunc>,
    slots: HashMap<u32, ModuleFunc>,
    failures: Vec<String>,
    observed: Observed,
}

impl WasmSide {
    pub fn new(engine: &Engine, caps: Caps) -> Result<(Self, Arena)> {
        let mut store = Store::new(engine, ());
        let module = Module::new(engine, memory_module(caps.shared))?;
        let instance = Instance::new(&mut store, &module, &[])?;
        let memory = instance
            .get_export(&mut store, MEMORY_EXPORT)
            .ok_or_else(|| wasmtime::format_err!("the memory module exports no memory"))?;
        let base = match &memory {
            Extern::Memory(memory) => memory.data_ptr(&store),
            Extern::SharedMemory(memory) => memory.data().as_ptr().cast_mut().cast::<u8>(),
            _ => wasmtime::bail!("the memory module exports something else"),
        };
        let arena = Arena::of(base);
        let table =
            Table::new(&mut store, TableType::new(RefType::FUNCREF, TABLE_SLOTS, None)?, Ref::Func(None))?;
        let base_address = arena.address_of(0);
        let generic = Func::wrap(&mut store, move |x: i64, cpu: i64, raw: i64, pc: i64| -> i64 {
            let epoch = epoch_at(usize::try_from(base_address).unwrap_or_default());
            let mut guest = FlatGuest::new(epoch, NoJit);
            let (cpu, regs) = cpu_and_registers(cpu.cast_unsigned(), x.cast_unsigned());
            generic_call(&mut guest, (regs, cpu), (raw.cast_unsigned(), pc.cast_unsigned())).cast_signed()
        });
        table.set(&mut store, u64::from(GENERIC_SLOT), Ref::Func(Some(generic)))?;
        let side = Self {
            engine: engine.clone(),
            store,
            memory,
            table,
            modules: HashMap::new(),
            slots: HashMap::new(),
            failures: Vec::new(),
            observed: Observed::default(),
        };
        Ok((side, arena))
    }

    fn build(&mut self, bytes: &[u8]) -> Result<ModuleFunc> {
        let module = Module::new(&self.engine, bytes)?;
        let mut imports = Vec::new();
        for import in module.imports() {
            match import.name() {
                IMPORT_MEMORY => imports.push(self.memory.clone()),
                IMPORT_TABLE => imports.push(Extern::Table(self.table)),
                other => wasmtime::bail!("the module imports {other}"),
            }
        }
        let instance = Instance::new(&mut self.store, &module, &imports)?;
        instance.get_typed_func(&mut self.store, ENTRY_EXPORT)
    }

    pub fn install(&mut self, slot: u32, bytes: &[u8]) -> bool {
        let func = match self.modules.get(bytes) {
            Some(func) => Ok(func.clone()),
            None => self.build(bytes),
        };
        let installed = func.and_then(|func| {
            self.table.set(&mut self.store, u64::from(slot), Ref::Func(Some(*func.func())))?;
            Ok(func)
        });
        match installed {
            Ok(func) => {
                self.slots.insert(slot, func.clone());
                self.modules.entry(bytes.to_vec()).or_insert(func);
                true
            }
            Err(error) => {
                self.record_failure(format!("module of {} bytes refused: {error:#}", bytes.len()));
                false
            }
        }
    }

    pub fn release(&mut self, slot: u32) {
        self.slots.remove(&slot);
        if let Err(error) = self.table.set(&mut self.store, u64::from(slot), Ref::Func(None)) {
            self.record_failure(format!("slot {slot} not released: {error:#}"));
        }
    }

    pub fn call(&mut self, slot: u32, arguments: (i64, i64, i64, i64)) -> Option<u64> {
        let func = self.slots.get(&slot)?.clone();
        match func.call(&mut self.store, arguments) {
            Ok(packed) => Some(packed.cast_unsigned()),
            Err(error) => {
                self.record_failure(format!("module in slot {slot} trapped: {error:#}"));
                None
            }
        }
    }

    pub fn fail(&mut self, message: String) {
        self.record_failure(message);
    }

    fn record_failure(&mut self, message: String) {
        assert!(
            self.failures.len() < FAILURES_BEFORE_ABORT,
            "the run loop kept calling modules after {FAILURES_BEFORE_ABORT} host failures, first: {}; latest: {message}",
            self.failures[0],
        );
        self.failures.push(message);
    }

    pub fn note_retired(&mut self, count: u64) {
        self.observed.retired = self.observed.retired.wrapping_add(count);
    }

    pub fn note_handback(&mut self, cause: String) {
        *self.observed.handbacks.entry(cause).or_default() += 1;
    }

    pub fn note_translated(&mut self, label: String) {
        *self.observed.translated.entry(label).or_default() += 1;
    }

    pub fn take_observed(&mut self) -> Observed {
        std::mem::take(&mut self.observed)
    }

    pub fn clear_slots(&mut self) {
        let slots: Vec<u32> = self.slots.keys().copied().collect();
        for slot in slots {
            self.release(slot);
        }
    }

    pub fn take_failures(&mut self) -> Vec<String> {
        std::mem::take(&mut self.failures)
    }

    #[must_use]
    pub fn compiled_modules(&self) -> usize {
        self.modules.len()
    }
}

impl fmt::Debug for WasmSide {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WasmSide")
            .field("modules", &self.modules.len())
            .field("slots", &self.slots.len())
            .field("failures", &self.failures)
            .finish_non_exhaustive()
    }
}
