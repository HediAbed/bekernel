use std::collections::HashMap;
use std::collections::hash_map::Entry;

use sha2::{Digest, Sha256};
use wasmtime::{
    Caller, Engine, Extern, Func, Instance, Linker, Module, Ref, Result, StoreLimits, StoreLimitsBuilder,
    Table, Val,
};

use host_core::{
    CAP_AVAILABLE, CAP_MEMORY32, CAP_SHARED, CAP_SIMD, CAP_TABLE, CAP_TAIL, COMPILED, FIRST_SLOT, JitNotes,
    MAX_MODULE_BYTES, REFUSED, REGISTER_FLAG, TAIL_CALL_PROBE, WARM_FLAG,
};

use crate::scheduler::KERNEL_MODULE;
use crate::state::HostState;

const WARM_ARGUMENTS: usize = 4;
const KERNEL_INSTANCES: usize = 1;
const KERNEL_TABLES: usize = 1;
const ENTRY_EXPORT: &str = "f";
const IMPORT_MEMORY: &str = "memory";
const IMPORT_TABLE: &str = "table";
pub const RETAINED_INSTANCE_LIMIT: usize = 24_576;

const DIGEST_BYTES: usize = 32;

type Digest256 = [u8; DIGEST_BYTES];

#[derive(Debug, Default, Clone, Copy)]
pub struct JitCounters {
    pub compiled: u64,
    pub reused: u64,
    pub refused: u64,
    pub freed: u64,
    pub retained: usize,
}

#[derive(Debug)]
pub struct JitState {
    table: Option<Table>,
    memory: Option<Extern>,
    shared: bool,
    saved: HashMap<u32, Option<Ref>>,
    instances: HashMap<Digest256, Func>,
    instantiated: usize,
    counters: JitCounters,
    notes: JitNotes,
}

impl JitState {
    #[must_use]
    pub fn new(memory: Extern, shared: bool) -> Self {
        Self::with_memory(Some(memory), shared)
    }

    #[must_use]
    pub fn detached() -> Self {
        Self::with_memory(None, false)
    }

    fn with_memory(memory: Option<Extern>, shared: bool) -> Self {
        Self {
            table: None,
            memory,
            shared,
            saved: HashMap::new(),
            instances: HashMap::new(),
            instantiated: 0,
            counters: JitCounters::default(),
            notes: JitNotes::default(),
        }
    }

    pub fn attach_table(&mut self, table: Option<Table>) {
        self.table = table;
    }

    #[must_use]
    pub fn counters(&self) -> JitCounters {
        JitCounters { retained: self.instantiated, ..self.counters }
    }

    #[must_use]
    pub fn is_shared(&self) -> bool {
        self.shared
    }

    fn capabilities(&self, engine: &Engine) -> i32 {
        if self.table.is_none() {
            return 0;
        }
        let shared = if self.shared { CAP_SHARED } else { 0 };
        let chaining = if Module::validate(engine, &TAIL_CALL_PROBE).is_ok() { CAP_TAIL } else { 0 };
        CAP_AVAILABLE | CAP_MEMORY32 | CAP_TABLE | CAP_SIMD | shared | chaining
    }
}

#[must_use]
pub fn store_limits(shared: bool) -> StoreLimits {
    StoreLimitsBuilder::new()
        .instances(KERNEL_INSTANCES + RETAINED_INSTANCE_LIMIT)
        .tables(KERNEL_TABLES)
        .memories(usize::from(!shared))
        .build()
}

fn instantiate_imports(module: &Module, memory: &Extern, table: Table) -> Result<Vec<Extern>> {
    module
        .imports()
        .map(|import| match import.name() {
            IMPORT_MEMORY => Ok(memory.clone()),
            IMPORT_TABLE => Ok(Extern::Table(table)),
            other => {
                Err(wasmtime::format_err!("the module imports {other}, which the host does not provide"))
            }
        })
        .collect()
}

async fn build_function(caller: &mut Caller<'_, HostState>, bytes: &[u8]) -> Result<Func> {
    let state = &caller.data().jit;
    let table = state.table.ok_or_else(|| wasmtime::format_err!("the kernel exports no function table"))?;
    let memory = state.memory.clone().ok_or_else(|| wasmtime::format_err!("no guest memory"))?;
    if state.instantiated >= RETAINED_INSTANCE_LIMIT {
        wasmtime::bail!("{RETAINED_INSTANCE_LIMIT} compiled blocks are already retained");
    }
    let module = Module::new(caller.engine(), bytes)?;
    let imports = instantiate_imports(&module, &memory, table)?;
    caller.data_mut().jit.instantiated += 1;
    let instance = Instance::new_async(&mut *caller, &module, &imports).await?;
    instance
        .get_func(&mut *caller, ENTRY_EXPORT)
        .ok_or_else(|| wasmtime::format_err!("the module does not export the function f"))
}

fn valid_slot(caller: &mut Caller<'_, HostState>, table: Table, slot: u32) -> bool {
    if slot < FIRST_SLOT || u64::from(slot) >= table.size(&*caller) {
        return false;
    }
    let holds_function = matches!(table.get(&mut *caller, u64::from(slot)), Some(Ref::Func(Some(_))));
    holds_function || caller.data().jit.saved.contains_key(&slot)
}

async fn warm(caller: &mut Caller<'_, HostState>, function: Func) -> Result<()> {
    let results = function.ty(&*caller).results().len();
    let mut outputs = vec![Val::I64(0); results];
    function.call_async(&mut *caller, &[Val::I64(0); WARM_ARGUMENTS], &mut outputs).await
}

async fn install(
    caller: &mut Caller<'_, HostState>,
    pointer: i64,
    length: i64,
    slot: i32,
    flags: i32,
) -> Result<()> {
    let length = usize::try_from(length)?;
    let slot = u32::try_from(slot)?;
    if length == 0 || u64::try_from(length).unwrap_or(u64::MAX) > MAX_MODULE_BYTES {
        wasmtime::bail!("bad module of {length} bytes for slot {slot}");
    }
    let table = caller.data().jit.table.ok_or_else(|| wasmtime::format_err!("no function table"))?;
    if !valid_slot(caller, table, slot) {
        wasmtime::bail!("bad slot {slot}");
    }
    let mut bytes = vec![0; length];
    caller.data().guest.read(u64::try_from(pointer)?, &mut bytes)?;
    let digest: Digest256 = Sha256::digest(&bytes).into();
    let known = caller.data().jit.instances.get(&digest).copied();
    let (function, reused) = match known {
        Some(function) => (function, true),
        None => (build_function(caller, &bytes).await?, false),
    };
    if flags.cast_unsigned() & WARM_FLAG != 0 {
        warm(caller, function).await?;
    }
    let previous = table.get(&mut *caller, u64::from(slot));
    table.set(&mut *caller, u64::from(slot), Ref::Func(Some(function)))?;
    let state = &mut caller.data_mut().jit;
    match state.saved.entry(slot) {
        Entry::Occupied(_) => state.counters.freed += 1,
        Entry::Vacant(vacant) => {
            vacant.insert(previous);
        }
    }
    if reused {
        state.counters.reused += 1;
    } else {
        state.instances.insert(digest, function);
        state.counters.compiled += 1;
    }
    Ok(())
}

fn release(caller: &mut Caller<'_, HostState>, slot: i32) -> Result<()> {
    let slot = u32::try_from(slot)?;
    let table = caller.data().jit.table.ok_or_else(|| wasmtime::format_err!("no function table"))?;
    let original = caller
        .data_mut()
        .jit
        .saved
        .remove(&slot)
        .ok_or_else(|| wasmtime::format_err!("slot {slot} does not contain a compiled block"))?;
    if let Some(original) = original {
        table.set(&mut *caller, u64::from(slot), original)?;
    }
    caller.data_mut().jit.counters.freed += 1;
    Ok(())
}

fn note(caller: &mut Caller<'_, HostState>, message: &str) {
    if let Some(line) = caller.data_mut().jit.notes.line(message) {
        caller.data().log.line(&line);
    }
}

async fn compile_or_refuse(caller: &mut Caller<'_, HostState>, request: (i64, i64, i32, i32)) -> i32 {
    let (pointer, length, slot, flags) = request;
    if flags.cast_unsigned() & REGISTER_FLAG != 0 {
        return COMPILED;
    }
    match install(caller, pointer, length, slot, flags).await {
        Ok(()) => COMPILED,
        Err(error) => {
            caller.data_mut().jit.counters.refused += 1;
            note(caller, &format!("compile into slot {slot} refused: {error:#}"));
            REFUSED
        }
    }
}

pub fn define(linker: &mut Linker<HostState>) -> Result<()> {
    linker.func_wrap(KERNEL_MODULE, "kw_host_jit_caps", |caller: Caller<'_, HostState>| {
        caller.data().jit.capabilities(caller.engine())
    })?;
    linker.func_wrap_async(
        KERNEL_MODULE,
        "kw_host_jit_compile",
        |mut caller: Caller<'_, HostState>, request: (i64, i64, i32, i32)| {
            Box::new(async move { compile_or_refuse(&mut caller, request).await })
        },
    )?;
    linker.func_wrap(KERNEL_MODULE, "kw_host_jit_free", |mut caller: Caller<'_, HostState>, slot: i32| {
        if let Err(error) = release(&mut caller, slot) {
            note(&mut caller, &format!("{error:#}"));
        }
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use wasmtime::{Memory, MemoryType, Store, TypedFunc};

    use super::*;
    use crate::abi::GuestMemory;
    use crate::engine::{block_on, new_engine};
    use crate::health::Health;
    use crate::log::Logger;
    use crate::state::CpuParts;

    const KERNEL: &str = r#"(module
        (import "env" "memory" (memory 1 1))
        (import "bekernel" "kw_host_jit_compile" (func $compile (param i64 i64 i32 i32) (result i32)))
        (import "bekernel" "kw_host_jit_free" (func $free (param i32)))
        (type $block (func (param i64 i64 i64 i64) (result i64)))
        (table (export "__indirect_function_table") 8 funcref)
        (func $original (type $block) (i64.const 7))
        (elem (i32.const 1) func $original $original $original)
        (func (export "compile") (param i64 i64 i32 i32) (result i32)
            (call $compile (local.get 0) (local.get 1) (local.get 2) (local.get 3)))
        (func (export "free") (param i32) (call $free (local.get 0)))
        (func (export "call") (param i32) (result i64)
            (call_indirect (type $block) (i64.const 0) (i64.const 0) (i64.const 0) (i64.const 0) (local.get 0))))"#;
    const BLOCK_42: &str = r#"(module
        (import "env" "memory" (memory 1 1))
        (import "env" "table" (table 8 funcref))
        (func (export "f") (param i64 i64 i64 i64) (result i64)
            (i32.store8 (i32.const 0) (i32.const 99))
            (i64.const 42)))"#;
    const BLOCK_OWN_MEMORY: &str = r#"(module
        (import "env" "memory" (memory 1 1))
        (import "env" "table" (table 8 funcref))
        (memory 1)
        (func (export "f") (param i64 i64 i64 i64) (result i64) (i64.const 1)))"#;
    const BLOCK_WITHOUT_ENTRY: &str = r#"(module
        (import "env" "memory" (memory 1 1))
        (import "env" "table" (table 8 funcref)))"#;
    const BLOCK_AT: u64 = 1024;
    const NO_FLAGS: i32 = 0;

    struct Rig {
        store: Store<HostState>,
        memory: Memory,
        compile: TypedFunc<(i64, i64, i32, i32), i32>,
        free: TypedFunc<i32, ()>,
        call: TypedFunc<i32, i64>,
    }

    fn rig() -> Rig {
        let engine = new_engine().unwrap();
        let module = Module::new(&engine, wat::parse_str(KERNEL).unwrap()).unwrap();
        let health = std::sync::Arc::new(Health::default());
        let mut store =
            Store::new(&engine, HostState::new(CpuParts::detached(Logger::new(|_| {}), health), None));
        store.limiter(|state| &mut state.limits);
        store.set_epoch_deadline(u64::MAX);
        let memory = Memory::new(&mut store, MemoryType::new(1, Some(1)).unwrap()).unwrap();
        let mut parts = CpuParts::detached(Logger::new(|_| {}), std::sync::Arc::new(Health::default()));
        parts.guest = GuestMemory::of_memory(memory, &store).unwrap();
        parts.jit = JitState::new(Extern::Memory(memory), false);
        *store.data_mut() = HostState::new(parts, None);
        let mut linker = Linker::new(&engine);
        linker.define(&store, "env", "memory", memory).unwrap();
        define(&mut linker).unwrap();
        let instance = block_on(linker.instantiate_async(&mut store, &module)).unwrap();
        let table = instance.get_export(&mut store, "__indirect_function_table").and_then(Extern::into_table);
        store.data_mut().jit.attach_table(table);
        Rig {
            compile: instance.get_typed_func(&mut store, "compile").unwrap(),
            free: instance.get_typed_func(&mut store, "free").unwrap(),
            call: instance.get_typed_func(&mut store, "call").unwrap(),
            memory,
            store,
        }
    }

    impl Rig {
        fn compile(&mut self, block: &str, slot: i32, flags: i32) -> i32 {
            let bytes = wat::parse_str(block).unwrap();
            self.memory.write(&mut self.store, usize::try_from(BLOCK_AT).unwrap(), &bytes).unwrap();
            let length = i64::try_from(bytes.len()).unwrap();
            block_on(
                self.compile
                    .call_async(&mut self.store, (i64::try_from(BLOCK_AT).unwrap(), length, slot, flags)),
            )
            .unwrap()
        }

        fn call(&mut self, slot: i32) -> i64 {
            block_on(self.call.call_async(&mut self.store, slot)).unwrap()
        }

        fn free(&mut self, slot: i32) {
            block_on(self.free.call_async(&mut self.store, slot)).unwrap();
        }

        fn first_byte(&self) -> u8 {
            self.memory.data(&self.store)[0]
        }
    }

    #[test]
    fn the_same_block_compiled_into_two_slots_is_built_once_and_both_slots_run_it() {
        let mut rig = rig();
        assert_eq!(rig.compile(BLOCK_42, 1, NO_FLAGS), COMPILED);
        assert_eq!(rig.compile(BLOCK_42, 2, NO_FLAGS), COMPILED);
        assert_eq!((rig.call(1), rig.call(2), rig.call(3)), (42, 42, 7));
        let counters = rig.store.data().jit.counters();
        assert_eq!((counters.compiled, counters.reused, counters.retained), (1, 1, 1));
    }

    #[test]
    fn a_cpu_registration_is_accepted_without_installing_or_refusing_anything() {
        let mut rig = rig();
        assert_eq!(rig.compile(BLOCK_42, 0, REGISTER_FLAG.cast_signed()), COMPILED);
        let counters = rig.store.data().jit.counters();
        assert_eq!((counters.compiled, counters.reused, counters.refused, counters.retained), (0, 0, 0, 0));
        assert_eq!(rig.call(1), 7);
    }

    #[test]
    fn freeing_a_slot_restores_the_function_it_held_before_and_a_second_free_is_only_logged() {
        let mut rig = rig();
        rig.compile(BLOCK_42, 1, NO_FLAGS);
        rig.free(1);
        assert_eq!(rig.call(1), 7);
        rig.free(1);
        rig.free(5);
        assert_eq!(rig.store.data().jit.counters().freed, 1);
    }

    #[test]
    fn a_slot_outside_the_table_or_holding_nothing_is_refused_and_never_overwritten() {
        let mut rig = rig();
        for slot in [0, 5, 7, 8, 99, -1] {
            assert_eq!(rig.compile(BLOCK_42, slot, NO_FLAGS), REFUSED, "slot {slot}");
        }
        assert_eq!(rig.store.data().jit.counters().refused, 6);
        assert_eq!(rig.store.data().jit.counters().compiled, 0);
    }

    #[test]
    fn compiling_again_into_a_slot_that_already_holds_a_block_replaces_it_and_counts_the_old_one_freed() {
        let mut rig = rig();
        rig.compile(BLOCK_42, 1, NO_FLAGS);
        assert_eq!(rig.compile(BLOCK_42, 1, NO_FLAGS), COMPILED);
        assert_eq!(rig.store.data().jit.counters().freed, 1);
        rig.free(1);
        assert_eq!(rig.call(1), 7);
    }

    #[test]
    fn the_warm_flag_runs_the_block_once_before_it_is_installed() {
        let mut rig = rig();
        rig.compile(BLOCK_42, 1, NO_FLAGS);
        assert_eq!(rig.first_byte(), 0);
        rig.compile(BLOCK_42, 2, WARM_FLAG.cast_signed());
        assert_eq!(rig.first_byte(), 99);
    }

    #[test]
    fn a_block_that_defines_its_own_memory_or_exports_no_entry_is_refused() {
        let mut rig = rig();
        assert_eq!(rig.compile(BLOCK_OWN_MEMORY, 1, NO_FLAGS), REFUSED);
        assert_eq!(rig.compile(BLOCK_WITHOUT_ENTRY, 1, NO_FLAGS), REFUSED);
        assert_eq!(rig.call(1), 7);
    }

    #[test]
    fn failed_instantiations_count_toward_the_retained_limit_and_past_it_every_compile_is_refused() {
        let mut rig = rig();
        rig.compile(BLOCK_WITHOUT_ENTRY, 1, NO_FLAGS);
        assert_eq!(rig.store.data().jit.counters().retained, 1);
        rig.store.data_mut().jit.instantiated = RETAINED_INSTANCE_LIMIT;
        assert_eq!(rig.compile(BLOCK_42, 2, NO_FLAGS), REFUSED);
        assert_eq!(rig.call(2), 7);
    }
    #[test]
    fn the_capabilities_carry_the_tail_bit_because_the_engine_accepts_the_probe() {
        let rig = rig();
        let caps = rig.store.data().jit.capabilities(rig.store.engine());
        assert_eq!(caps, CAP_AVAILABLE | CAP_MEMORY32 | CAP_TABLE | CAP_SIMD | CAP_TAIL);
    }

    #[test]
    fn an_engine_that_rejects_tail_calls_gets_no_tail_bit() {
        let mut config = wasmtime::Config::new();
        config.wasm_tail_call(false);
        let engine = Engine::new(&config).unwrap();
        let mut store = Store::new(&engine, ());
        let table = Table::new(
            &mut store,
            wasmtime::TableType::new(wasmtime::RefType::FUNCREF, 1, None).unwrap(),
            Ref::Func(None),
        )
        .unwrap();
        let mut jit = JitState::detached();
        jit.attach_table(Some(table));
        assert_eq!(jit.capabilities(&engine), CAP_AVAILABLE | CAP_MEMORY32 | CAP_TABLE | CAP_SIMD);
    }
}
