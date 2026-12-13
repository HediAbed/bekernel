use host_browser::abi::{self, Bridge};
use host_browser::{BrowserRing, Handle, executor, request};
use host_core::{
    BadRingSize, ConsoleWriter, InitFlagNotDone, MessageKind, SECONDARY_ENTRY, bridge, check_init_flag,
};

use crate::cpu::{Boot, Cpu, with_cpu, word_index};

const TABLE_EXPORT: &str = "__indirect_function_table";
const FORK_EXPORT: &str = "ret_from_fork";
const NO_CODE: i32 = 0;
const NO_FLAG: u32 = 0;
const NO_VALUE: u32 = 0;

#[derive(Debug, thiserror::Error)]
enum BootError {
    #[error("{0}")]
    Bridge(String),
    #[error(transparent)]
    ConsoleRing(#[from] BadRingSize),
    #[error("the browser does not support JSPI (WebAssembly.Suspending and WebAssembly.promising)")]
    NoJspi,
    #[error(transparent)]
    InitFlag(#[from] InitFlagNotDone),
    #[error("instantiation failed: {0}")]
    Instantiate(String),
    #[error("the kernel does not export {SECONDARY_ENTRY}")]
    NoEntry,
    #[error("{0}")]
    Attach(String),
}

fn message_of(error: Handle) -> String {
    let message = abi::error_message_of(error);
    abi::release(error);
    message
}

pub fn start(boot: Boot, idle: u64) {
    executor().spawn(async move {
        if let Err(error) = run(boot, idle).await {
            with_cpu(|cpu| cpu.fatal(&error.to_string()));
        }
    });
    executor().run();
}

async fn run(boot: Boot, idle: u64) -> Result<(), BootError> {
    with_cpu(|cpu| cpu.prepare(boot))?;
    let (tag, instantiated) = request(|event| {
        let handle = event.keep();
        if event.failed { Err(handle) } else { Ok(handle) }
    });
    abi::start_instantiate(boot.module, boot.memory, tag);
    let instance = instantiated.await.map_err(|error| BootError::Instantiate(message_of(error)))?;
    with_cpu(|cpu| cpu.launch(instance, idle))
}

fn console_for(bridge: Bridge, ring: Handle) -> Result<ConsoleWriter<BrowserRing>, BootError> {
    Ok(ConsoleWriter::new(BrowserRing::new(bridge, ring))?)
}

impl Cpu {
    fn prepare(&self, boot: Boot) -> Result<(), BootError> {
        self.begin(boot);
        self.platform.attach_guest(boot.memory);
        let bridge = abi::attach_bridge(boot.memory, Some(boot.console), &bridge::names())
            .map_err(|error| BootError::Bridge(message_of(error)))?;
        self.platform.attach_bridge(bridge);
        self.attach(bridge, console_for(bridge, boot.console)?);
        if !abi::has_jspi() {
            return Err(BootError::NoJspi);
        }
        let flag = if boot.init_flag == NO_FLAG {
            NO_VALUE
        } else {
            abi::load(boot.memory, word_index(boot.init_flag)).cast_unsigned()
        };
        Ok(check_init_flag(u64::from(boot.init_flag), flag)?)
    }

    fn launch(&self, instance: Handle, idle: u64) -> Result<(), BootError> {
        if !abi::exports_function(instance, SECONDARY_ENTRY) {
            return Err(BootError::NoEntry);
        }
        self.jit.engine().attach(abi::table_of(instance, TABLE_EXPORT), true);
        abi::attach_stacks(instance, self.stacks_tag, FORK_EXPORT)
            .map_err(|error| BootError::Attach(message_of(error)))?;
        abi::post_cpu_code(MessageKind::Running, NO_CODE);
        abi::start_stacks_with(instance, self.stacks_tag, SECONDARY_ENTRY, idle);
        Ok(())
    }
}
