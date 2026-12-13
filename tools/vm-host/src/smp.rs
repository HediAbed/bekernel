use host_core::{InitFlagNotDone, SECONDARY_ENTRY, check_init_flag, cpu_text};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use wasmtime::{Engine, Extern, Linker, Module, SharedMemory, Store};

use crate::abi::GuestMemory;
use crate::engine::block_on;
use crate::health::Health;
use crate::imports::{NOT_SUPPORTED, define_secondary};
use crate::interrupts::{IPI_STOP, Interrupts};
use crate::jit::{self, JitState};
use crate::log::Logger;
use crate::scheduler::{self, Entry, RunEnd, Scheduler, StartCall};
use crate::state::{CpuParts, HostState};
use crate::streams::Streams;
use crate::watchdog;

const SECONDARY_STACK_BYTES: usize = 8 * 1024 * 1024;
const FORK_ENTRY: &str = "ret_from_fork";
const TABLE_EXPORT: &str = "__indirect_function_table";
const MEMORY_IMPORT: (&str, &str) = ("env", "memory");
const JOIN_POLL: Duration = Duration::from_millis(5);

#[derive(Debug, thiserror::Error)]
enum SecondaryError {
    #[error("{0}")]
    Wasm(#[from] wasmtime::Error),
    #[error(transparent)]
    InitFlag(#[from] InitFlagNotDone),
    #[error("{0}")]
    Guest(#[from] device_kit::GuestFault),
}

#[derive(Debug)]
pub struct SmpPool {
    pub engine: Engine,
    pub module: Module,
    pub memory: SharedMemory,
    pub guest: GuestMemory,
    pub cpus: u32,
    pub epoch: Instant,
    pub interrupts: Arc<Interrupts>,
    pub health: Arc<Health>,
    pub streams: Streams,
    pub log: Logger,
    pub init_flag: AtomicU64,
    handles: Mutex<Vec<JoinHandle<()>>>,
}

impl SmpPool {
    #[must_use]
    pub fn new(parts: PoolParts) -> Self {
        Self {
            engine: parts.engine,
            module: parts.module,
            memory: parts.memory,
            guest: parts.guest,
            cpus: parts.cpus,
            epoch: parts.epoch,
            interrupts: parts.interrupts,
            health: parts.health,
            streams: parts.streams,
            log: parts.log,
            init_flag: AtomicU64::new(0),
            handles: Mutex::new(Vec::new()),
        }
    }

    pub fn stop_cpu0(&self) {
        self.interrupts.raise_bits(IPI_STOP);
    }

    pub fn join_all(&self, patience: Duration) {
        self.health.stop();
        let handles = std::mem::take(&mut *self.handles.lock().unwrap_or_else(PoisonError::into_inner));
        let deadline = Instant::now() + patience;
        for handle in handles {
            while !handle.is_finished() && Instant::now() < deadline {
                thread::sleep(JOIN_POLL);
            }
            if handle.is_finished() {
                let _ = handle.join();
            }
        }
    }
}

pub struct PoolParts {
    pub engine: Engine,
    pub module: Module,
    pub memory: SharedMemory,
    pub guest: GuestMemory,
    pub cpus: u32,
    pub epoch: Instant,
    pub interrupts: Arc<Interrupts>,
    pub health: Arc<Health>,
    pub streams: Streams,
    pub log: Logger,
}

fn check_initialised(pool: &SmpPool) -> Result<(), SecondaryError> {
    let address = pool.init_flag.load(Ordering::Acquire);
    let value = pool.guest.word(address)?.load(Ordering::SeqCst);
    Ok(check_init_flag(address, value)?)
}

fn run_secondary(pool: &Arc<SmpPool>, cpu: u32, idle: i64) -> Result<RunEnd, SecondaryError> {
    check_initialised(pool)?;
    let parts = CpuParts {
        switch: Arc::default(),
        guest: pool.guest.clone(),
        jit: JitState::new(Extern::SharedMemory(pool.memory.clone()), true),
        log: pool.log.clone(),
        health: pool.health.clone(),
        cpu,
        cpus: pool.cpus,
        epoch: pool.epoch,
        pool: Some(pool.clone()),
    };
    let mut store = Store::new(&pool.engine, HostState::new(parts, None));
    store.limiter(|state| &mut state.limits);
    watchdog::arm(&mut store);
    let mut linker: Linker<HostState> = Linker::new(&pool.engine);
    linker.define(&store, MEMORY_IMPORT.0, MEMORY_IMPORT.1, Extern::SharedMemory(pool.memory.clone()))?;
    define_secondary(&mut linker)?;
    jit::define(&mut linker)?;
    scheduler::define(&mut linker)?;
    linker.define_unknown_imports_as_traps(&pool.module)?;
    let instance = block_on(linker.instantiate_async(&mut store, &pool.module))?;
    let table = instance.get_export(&mut store, TABLE_EXPORT).and_then(Extern::into_table);
    store.data_mut().jit.attach_table(table);
    let entry = Entry {
        start: StartCall::Secondary(instance.get_typed_func(&mut store, SECONDARY_ENTRY)?, idle),
        ret_from_fork: instance.get_typed_func(&mut store, FORK_ENTRY)?,
    };
    Ok(Scheduler::new(&mut store, entry).run())
}

fn report(pool: &SmpPool, cpu: u32, outcome: Result<RunEnd, SecondaryError>) {
    match outcome {
        Ok(RunEnd::Exit(code)) => pool.health.request_exit(code),
        Ok(RunEnd::Stopped(_)) => {}
        Ok(RunEnd::Fatal(message) | RunEnd::Trap(message)) => pool.health.fail(cpu_text(cpu, &message)),
        Err(error) => pool.health.fail(cpu_text(cpu, &error.to_string())),
    }
    pool.stop_cpu0();
}

pub fn start_cpu(pool: &Arc<SmpPool>, cpu: u32, idle: i64) -> i32 {
    if cpu < 1 || cpu >= pool.cpus || pool.health.is_stopping() {
        return NOT_SUPPORTED;
    }
    let worker = pool.clone();
    let spawned =
        thread::Builder::new().name(format!("cpu{cpu}")).stack_size(SECONDARY_STACK_BYTES).spawn(move || {
            let outcome = run_secondary(&worker, cpu, idle);
            report(&worker, cpu, outcome);
        });
    match spawned {
        Ok(handle) => {
            pool.handles.lock().unwrap_or_else(PoisonError::into_inner).push(handle);
            0
        }
        Err(_) => NOT_SUPPORTED,
    }
}
