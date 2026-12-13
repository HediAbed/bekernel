use std::rc::Rc;

use device_kit::number::exact_u64;
use device_wasi::{Wasi, encode_setup};
use host_browser::abi::Bridge;
use host_browser::{BrowserRing, Handle, abi, executor, request};
use host_core::{
    BadRingSize, ConsoleWriter, exhausted_text, failure_text, gives_up_after, initrd_room, memory_pages,
    memory_sizes, plan_cpus, recovered_line, wanted_cpus,
};
use kernel_abi::{CMDLINE_SECTION, INITRD_SECTION};

use super::{Kernel, Session, Stage, with_kernel};

const KERNEL_MODULE: &str = "bekernel";
const SMP_IMPORT: &str = "wasm_cpu_start";
const IRQ_EXPORT: &str = "wasm_host_irqs";
const TABLE_EXPORT: &str = "__indirect_function_table";
const INIT_FLAG_EXPORT: &str = "__wasm_init_memory_flag";
const END_EXPORT: &str = "_end";
const FORK_EXPORT: &str = "ret_from_fork";
const ENTRY_EXPORT: &str = "_start";
const PROGRAM_NAME: &str = "vmlinux";
const INITRD_FILE: &str = "initrd";

#[derive(Debug, thiserror::Error)]
pub enum BootError {
    #[error("vmlinux must import its memory")]
    NoMemoryImport,
    #[error("{0}")]
    Memory(String),
    #[error("the WASI setup is not valid")]
    Setup,
    #[error("{0}")]
    Instantiate(String),
    #[error("missing export {0}")]
    MissingExport(&'static str),
    #[error("{0}")]
    InitrdRoom(String),
    #[error("{0}")]
    Attach(String),
    #[error(transparent)]
    ConsoleRing(#[from] BadRingSize),
    #[error("{0}")]
    Bridge(String),
}

#[derive(Debug, Clone)]
pub struct BootRequest {
    pub module: Handle,
    pub memory_mib: u32,
    pub fallbacks: Vec<u32>,
    pub cpus: f64,
    pub console: Option<Handle>,
}

fn message_of(error: Handle) -> String {
    let message = abi::error_message_of(error);
    abi::release(error);
    message
}

fn address_of(value: f64) -> u32 {
    exact_u64(value).and_then(|address| u32::try_from(address).ok()).unwrap_or_default()
}

pub fn start(request: BootRequest) {
    executor().spawn(async move {
        if let Err(error) = run(&request).await {
            with_kernel(|kernel| kernel.fail_boot(&error.to_string()));
        }
    });
    executor().run();
}

async fn run(request: &BootRequest) -> Result<(), BootError> {
    let memory = with_kernel(|kernel| kernel.prepare(request))?;
    let (tag, instantiated) = request_instance();
    abi::start_instantiate(request.module, memory, tag);
    let instance = instantiated.await.map_err(|error| BootError::Instantiate(message_of(error)))?;
    with_kernel(|kernel| kernel.launch(instance))
}

fn request_instance() -> (u32, host_core::Completion<Result<Handle, Handle>>) {
    request(|event| {
        let handle = event.keep();
        if event.failed { Err(handle) } else { Ok(handle) }
    })
}

impl Kernel {
    fn prepare(&self, request: &BootRequest) -> Result<Handle, BootError> {
        let module = request.module;
        let shared = abi::module_imports_function(module, KERNEL_MODULE, SMP_IMPORT);
        let cpus = self.plan_cpus(request, shared);
        if !abi::module_imports_a_memory(module) {
            return Err(BootError::NoMemoryImport);
        }
        let initrd = abi::custom_section_of(module, INITRD_SECTION).map(|handle| {
            let length = usize::try_from(abi::length_of(handle)).unwrap_or_default();
            (handle, length)
        });
        let cmdline = abi::custom_section_of(module, CMDLINE_SECTION).map(|handle| {
            let length = usize::try_from(abi::length_of(handle)).unwrap_or_default();
            self.platform.read_text(handle, length)
        });
        let memory = self.allocate_memory(request, shared, initrd.map_or(0, |(_, length)| length as u64))?;
        self.platform.attach_guest(memory);
        let bridge = abi::attach_bridge(memory, request.console, &bridge_names())
            .map_err(|error| BootError::Bridge(message_of(error)))?;
        self.platform.attach_bridge(bridge);
        let console = console_for(cpus, request.console, bridge)?;
        let wasi = wasi_for(cmdline.as_deref().unwrap_or_default(), initrd.map(|(_, length)| length))?;
        *self.wasi.borrow_mut() = Some(Rc::new(wasi));
        *self.session.borrow_mut() = Session {
            module: Some(module),
            memory: Some(memory),
            shared,
            initrd,
            console,
            cpus,
            ring: request.console,
            ..Session::default()
        };
        self.stage(Stage::Instantiate);
        Ok(memory)
    }

    fn plan_cpus(&self, request: &BootRequest, smp_kernel: bool) -> u32 {
        let planned = plan_cpus(wanted_cpus(request.cpus), smp_kernel, || abi::cpu_support().blocker());
        if let Some(line) = &planned.log {
            self.log(line);
        }
        planned.cpus
    }

    fn allocate_memory(
        &self,
        request: &BootRequest,
        shared: bool,
        initrd_bytes: u64,
    ) -> Result<Handle, BootError> {
        let mut failures = Vec::new();
        for mib in memory_sizes(request.memory_mib, &request.fallbacks) {
            match abi::new_memory(memory_pages(mib), shared) {
                Ok(memory) => {
                    if let Some(line) = recovered_line(mib, &failures) {
                        self.log(&line);
                    }
                    self.stage(Stage::Memory {
                        mib,
                        requested_mib: request.memory_mib,
                        failures: failures.clone(),
                    });
                    return Ok(memory);
                }
                Err(error) => {
                    failures.push(failure_text(mib, &message_of(error)));
                    if gives_up_after(mib, initrd_bytes) {
                        break;
                    }
                }
            }
        }
        Err(BootError::Memory(exhausted_text(&failures)))
    }

    fn launch(&self, instance: Handle) -> Result<(), BootError> {
        let irq = abi::global_of(instance, IRQ_EXPORT).ok_or(BootError::MissingExport(IRQ_EXPORT))?;
        let table = abi::table_of(instance, TABLE_EXPORT);
        let init_flag = abi::global_of(instance, INIT_FLAG_EXPORT).map_or(0, address_of);
        let kernel_end = abi::global_of(instance, END_EXPORT).and_then(exact_u64).unwrap_or_default();
        let shared = {
            let mut session = self.session.borrow_mut();
            session.instance = Some(instance);
            session.init_flag = init_flag;
            session.shared
        };
        self.attach_irq_word(address_of(irq));
        self.jit.engine().attach(table, shared);
        let initrd_bytes = self.session.borrow().initrd.map_or(0, |(_, length)| length as u64);
        initrd_room(self.platform.guest_size(), initrd_bytes, kernel_end).map_err(BootError::InitrdRoom)?;
        abi::attach_stacks(instance, self.tags.stacks, FORK_EXPORT)
            .map_err(|error| BootError::Attach(message_of(error)))?;
        self.stage(Stage::Start);
        abi::start_stacks(instance, self.tags.stacks, ENTRY_EXPORT);
        Ok(())
    }
}

fn bridge_names() -> String {
    host_core::bridge::names()
}

fn console_for(
    cpus: u32,
    ring: Option<Handle>,
    bridge: Bridge,
) -> Result<Option<ConsoleWriter<BrowserRing>>, BootError> {
    match ring {
        Some(ring) if cpus > 1 => Ok(Some(ConsoleWriter::new(BrowserRing::new(bridge, ring))?)),
        _ => Ok(None),
    }
}

fn wasi_for(cmdline: &str, initrd: Option<usize>) -> Result<Wasi, BootError> {
    let arguments: Vec<&str> =
        if cmdline.is_empty() { vec![PROGRAM_NAME] } else { vec![PROGRAM_NAME, cmdline] };
    let files: Vec<(&str, u64)> = initrd.map(|length| (INITRD_FILE, length as u64)).into_iter().collect();
    Wasi::from_setup(&encode_setup(&arguments, &files)).map_err(|_| BootError::Setup)
}
