use std::fs;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use wasmtime::{Engine, Extern, Instance, Linker, Module, Store, Val};

use super::config::{DiskSpec, VmConfig};
use super::error::VmError;
use super::ram::{Ram, allocate};
use crate::block_device::BlockDevices;
use crate::bundle::{BootSections, bundled_boot};
use crate::disk::FileDisk;
use crate::engine::{block_on, imports_smp, new_engine};
use crate::events::{Remote, event_channel};
use crate::exit::ExitReport;
use crate::health::Health;
use crate::imports::{
    define_cpu_start, define_devices, define_input, define_input_absent, define_kernel_basics, define_net,
    define_network_absent, define_sound, define_sound_absent, define_virtio, define_virtio_absent,
    define_wasi,
};
use crate::input_device::InputHostDevice;
use crate::interrupts::Interrupts;
use crate::jit::{self, JitState};
use crate::link::DeviceLink;
use crate::machine::{Machine, OptionalDevices, RequiredDevices};
use crate::net::NetHostDevice;
use crate::scheduler::{self, Entry, Scheduler, StartCall};
use crate::smp::{PoolParts, SmpPool};
use crate::sound::SoundHostDevice;
use crate::state::{CpuParts, HostState};
use crate::streams::{StderrTail, Streams};
use crate::virtio::{VirtioBus, VirtioMemory};
use crate::vsock::ChannelPeer;
use crate::vsock_device::VsockHostDevice;
use crate::wasi_device::WasiDevice;
use crate::watchdog;
use host_core::GpuModel;

const MEMORY_IMPORT: (&str, &str) = ("env", "memory");
const TABLE_EXPORT: &str = "__indirect_function_table";
const IRQ_EXPORT: &str = "wasm_host_irqs";
const INIT_FLAG_EXPORT: &str = "__wasm_init_memory_flag";
const START_EXPORT: &str = "_start";
const FORK_EXPORT: &str = "ret_from_fork";
const IRQ_LINE_BLOCK: u32 = crate::interrupts::IRQ_BLOCK;
const IRQ_LINE_VSOCK: u32 = crate::interrupts::IRQ_VSOCK;
const IRQ_LINE_VIRTIO: u32 = crate::interrupts::IRQ_VIRTIO;
const IRQ_LINE_INPUT: u32 = crate::interrupts::IRQ_INPUT;
const IRQ_LINE_NET: u32 = crate::interrupts::IRQ_NET;
const SECONDARY_JOIN_PATIENCE: Duration = Duration::from_secs(5);

struct Kernel {
    wasm: Vec<u8>,
    boot: BootSections,
}

fn read_kernel(path: &std::path::Path) -> Result<Vec<u8>, VmError> {
    fs::read(path).map_err(|source| VmError::Kernel { path: path.to_path_buf(), source })
}

fn load_kernel(config: &VmConfig) -> Result<Kernel, VmError> {
    let bundle = read_kernel(&config.kernel)?;
    let boot = bundled_boot(&bundle)?.boot_sections()?;
    if config.cpus <= 1 {
        return Ok(Kernel { wasm: bundle, boot });
    }
    let smp = config.smp_kernel.as_ref().ok_or(VmError::NoSmpKernel(config.cpus))?;
    Ok(Kernel { wasm: read_kernel(smp)?, boot })
}

fn open_disks(config: &VmConfig, log: &crate::log::Logger) -> Result<Vec<FileDisk>, VmError> {
    let mut files = Vec::new();
    for path in &config.layers {
        let disk = FileDisk::open(path, true)?;
        disk.verify_layer(&mut |note| log.line(note))?;
        files.push(disk);
    }
    for DiskSpec { path, read_only } in &config.disks {
        files.push(FileDisk::open(path, *read_only)?);
    }
    Ok(files)
}

fn global_address(instance: &Instance, store: &mut Store<HostState>, name: &str) -> Option<u64> {
    let global = instance.get_global(&mut *store, name)?;
    match global.get(&mut *store) {
        Val::I64(value) => Some(value.cast_unsigned()),
        Val::I32(value) => Some(u64::from(value.cast_unsigned())),
        _ => None,
    }
}

struct Shell {
    interrupts: Arc<Interrupts>,
    health: Arc<Health>,
    streams: Streams,
    remote: Remote,
    events: std::sync::mpsc::Receiver<crate::events::HostEvent>,
}

fn shell(config: &VmConfig) -> Shell {
    let interrupts = Arc::new(Interrupts::default());
    let (remote, events) = event_channel(interrupts.clone());
    let streams = Streams { console: config.console.clone(), stderr: StderrTail::default() };
    Shell { interrupts, health: Arc::new(Health::default()), streams, remote, events }
}

fn optional_devices(config: &VmConfig, shell: &Shell, ram: &Ram) -> OptionalDevices {
    let link = |line: u32| DeviceLink::new(ram.guest.clone(), shell.interrupts.clone(), Some(line));
    let virtio = config.display.map(|display| {
        let log = config.log.clone();
        let mut bus =
            VirtioBus::new(VirtioMemory::new(link(IRQ_LINE_VIRTIO)), Box::new(move |text| log.line(text)));
        bus.add(Box::new(GpuModel::new(display, config.display_dpi)));
        bus
    });
    let input = config.display.map(|_| InputHostDevice::new(link(IRQ_LINE_INPUT)));
    let net = config.network.as_ref().map(|policy| {
        NetHostDevice::new(link(IRQ_LINE_NET), shell.remote.clone(), config.log.clone(), policy.clone())
    });
    let sound = config.sound.as_ref().map(|ring| {
        let silent = DeviceLink::new(ram.guest.clone(), shell.interrupts.clone(), None);
        SoundHostDevice::new(silent, ring.clone())
    });
    OptionalDevices { virtio, input, net, sound }
}

fn build_machine(
    config: &VmConfig,
    kernel: &Kernel,
    shell: Shell,
    ram: &Ram,
    started: Instant,
) -> Result<(Machine, Remote), VmError> {
    let link = |line: Option<u32>| DeviceLink::new(ram.guest.clone(), shell.interrupts.clone(), line);
    let wasi = WasiDevice::new(
        link(None),
        &kernel.boot.cmdline,
        kernel.boot.initrd.clone(),
        shell.streams.clone(),
        started,
    )?;
    let block = BlockDevices::new(link(Some(IRQ_LINE_BLOCK)), open_disks(config, &config.log)?);
    let mut vsock = VsockHostDevice::new(link(Some(IRQ_LINE_VSOCK)));
    for (port, handler) in &config.vsock_handlers {
        let handler = handler.clone();
        let remote = shell.remote.clone();
        vsock.listen(
            *port,
            Box::new(move |key| {
                let (peer, stream) = ChannelPeer::accepted(key, remote.clone());
                handler(stream);
                peer
            }),
        );
    }
    let optional = optional_devices(config, &shell, ram);
    let machine = Machine::new(
        shell.interrupts,
        shell.health,
        shell.events,
        RequiredDevices { wasi, block, vsock },
        optional,
    );
    Ok((machine, shell.remote))
}

fn link_kernel(linker: &mut Linker<HostState>, config: &VmConfig) -> wasmtime::Result<()> {
    define_wasi(linker)?;
    define_devices(linker)?;
    if config.sound.is_some() {
        define_sound(linker)?;
    } else {
        define_sound_absent(linker)?;
    }
    define_kernel_basics(linker)?;
    if config.display.is_some() {
        define_virtio(linker)?;
        define_input(linker)?;
    } else {
        define_virtio_absent(linker)?;
        define_input_absent(linker)?;
    }
    if config.network.is_some() {
        define_net(linker)?;
    } else {
        define_network_absent(linker)?;
    }
    define_cpu_start(linker)?;
    jit::define(linker)?;
    scheduler::define(linker)
}

fn make_pool(
    engine: &Engine,
    module: &Module,
    ram: &Ram,
    cpus: u32,
    shell: &Shell,
    (log, epoch): (&crate::log::Logger, Instant),
) -> Option<Arc<SmpPool>> {
    let Extern::SharedMemory(memory) = &ram.memory else { return None };
    Some(Arc::new(SmpPool::new(PoolParts {
        engine: engine.clone(),
        module: module.clone(),
        memory: memory.clone(),
        guest: ram.guest.clone(),
        cpus,
        epoch,
        interrupts: shell.interrupts.clone(),
        health: shell.health.clone(),
        streams: shell.streams.clone(),
        log: log.clone(),
    })))
}

pub fn run(config: &VmConfig, ready: &Sender<Result<Remote, VmError>>) -> Result<ExitReport, VmError> {
    let epoch = Instant::now();
    let kernel = load_kernel(config)?;
    let engine = new_engine()?;
    let module = Module::new(&engine, &kernel.wasm)?;
    let shared = imports_smp(&module);
    let shell = shell(config);
    let (interrupts, health, streams) =
        (shell.interrupts.clone(), shell.health.clone(), shell.streams.clone());
    let mut store =
        Store::new(&engine, HostState::new(CpuParts::detached(config.log.clone(), health.clone()), None));
    store.limiter(|state| &mut state.limits);
    watchdog::disarm(&mut store);
    let ram = allocate(&engine, &mut store, config.memory_mib, shared)?;
    let pool = make_pool(&engine, &module, &ram, config.cpus, &shell, (&config.log, epoch));
    let (machine, remote) = build_machine(config, &kernel, shell, &ram, epoch)?;
    let parts = CpuParts {
        switch: Arc::default(),
        guest: ram.guest.clone(),
        jit: JitState::new(ram.memory.clone(), ram.shared),
        log: config.log.clone(),
        health: health.clone(),
        cpu: 0,
        cpus: config.cpus,
        epoch,
        pool: pool.clone(),
    };
    *store.data_mut() = HostState::new(parts, Some(machine));
    let mut linker: Linker<HostState> = Linker::new(&engine);
    linker.define(&store, MEMORY_IMPORT.0, MEMORY_IMPORT.1, ram.memory.clone())?;
    link_kernel(&mut linker, config)?;
    let instance = block_on(linker.instantiate_async(&mut store, &module))?;
    let table = instance.get_export(&mut store, TABLE_EXPORT).and_then(Extern::into_table);
    store.data_mut().jit.attach_table(table);
    let irq = global_address(&instance, &mut store, IRQ_EXPORT)
        .ok_or_else(|| VmError::Wasm(format!("the kernel exports no {IRQ_EXPORT}")))?;
    interrupts.attach(ram.guest.clone(), irq);
    if let (Some(pool), Some(flag)) = (&pool, global_address(&instance, &mut store, INIT_FLAG_EXPORT)) {
        pool.init_flag.store(flag, std::sync::atomic::Ordering::Release);
    }
    let entry = Entry {
        start: StartCall::Primary(instance.get_typed_func(&mut store, START_EXPORT)?),
        ret_from_fork: instance.get_typed_func(&mut store, FORK_EXPORT)?,
    };
    watchdog::arm(&mut store);
    let ticker = watchdog::start_ticker(engine.clone(), health.clone());
    let _ = ready.send(Ok(remote));
    let (end, switches) = {
        let mut scheduler = Scheduler::new(&mut store, entry);
        (scheduler.run(), scheduler.switches())
    };
    health.stop();
    let _ = ticker.join();
    if let Some(pool) = &pool {
        pool.join_all(SECONDARY_JOIN_PATIENCE);
    }
    let flushed = match store.data_mut().machine() {
        Ok(machine) => machine.shutdown(),
        Err(_) => Ok(()),
    };
    let counters = store.data().jit.counters();
    let mut report = ExitReport::from_run(end, &streams.stderr.text(), counters, switches);
    report.flush_error = flushed.err().map(|error| error.to_string());
    Ok(report)
}
