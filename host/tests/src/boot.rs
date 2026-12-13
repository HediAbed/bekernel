use std::cell::RefCell;
use std::rc::Rc;

use host_browser::js;
use host_browser::{Endpoint, Handle, abi, once};
use host_core::{
    BootSpec, BootStage, CONTROL_SIZE, ExitInfo, Feed, FromWorker, KernelSource, Progress, Stream, ToWorker,
    stream,
};

use crate::kernel::Kernel;

pub const DEADLINE_MS: f64 = 15_000.0;
pub const MEMORY_MIB: u32 = 64;
const ONE_CPU: u32 = 1;
const NO_TOKEN: u32 = 0;

#[derive(Debug)]
enum Item {
    Message(FromWorker),
    Failure(String),
    Timeout,
}

#[derive(Debug, Clone)]
pub struct Boot {
    pub memory_mib: u32,
    pub fallbacks: Vec<u32>,
    pub cpus: u32,
    pub console: Option<Handle>,
    pub display: Option<host_core::SizeRequest>,
    pub layers: Vec<host_core::DiskSpec>,
    pub disks: Vec<host_core::DiskSpec>,
}

impl Default for Boot {
    fn default() -> Self {
        Self {
            memory_mib: MEMORY_MIB,
            fallbacks: Vec::new(),
            cpus: ONE_CPU,
            console: None,
            display: None,
            layers: Vec::new(),
            disks: Vec::new(),
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct Outcome {
    pub messages: Vec<FromWorker>,
}

impl Outcome {
    #[must_use]
    pub fn progress(&self) -> Vec<Progress> {
        self.messages
            .iter()
            .filter_map(|message| match message {
                FromWorker::Progress(progress) => Some(progress.clone()),
                _ => None,
            })
            .collect()
    }

    #[must_use]
    pub fn logs(&self) -> Vec<String> {
        self.messages
            .iter()
            .filter_map(|message| match message {
                FromWorker::Log(line) => Some(line.clone()),
                _ => None,
            })
            .collect()
    }

    #[must_use]
    pub fn output(&self) -> Vec<u8> {
        self.messages
            .iter()
            .filter_map(|message| match message {
                FromWorker::Output(bytes) => Some(bytes.clone()),
                _ => None,
            })
            .flatten()
            .collect()
    }

    #[must_use]
    pub fn exit(&self) -> Option<ExitInfo> {
        self.messages.iter().find_map(|message| match message {
            FromWorker::Exit(info) => Some(info.clone()),
            _ => None,
        })
    }

    #[must_use]
    pub fn boot_error(&self) -> Option<(BootStage, String)> {
        self.messages.iter().find_map(|message| match message {
            FromWorker::BootError { stage, message } => Some((*stage, message.clone())),
            _ => None,
        })
    }
}

pub struct Machine {
    endpoint: Endpoint,
    feed: Feed<Item>,
    items: Stream<Item>,
    seen: RefCell<Vec<FromWorker>>,
    control: Handle,
}

impl Machine {
    pub fn spawn() -> Result<Self, String> {
        let (feed, items) = stream();
        let (received, failed) = (feed.clone(), feed.clone());
        let endpoint = Endpoint::worker(
            FromWorker::shape,
            Rc::new(move |wire| match FromWorker::decode(&wire) {
                Ok(message) => received.push(Item::Message(message)),
                Err(error) => received.push(Item::Failure(error.to_string())),
            }),
            Rc::new(move |failure| failed.push(Item::Failure(failure.described))),
        )?;
        Ok(Self {
            endpoint,
            feed,
            items,
            seen: RefCell::default(),
            control: abi::new_shared_buffer(CONTROL_SIZE),
        })
    }

    #[must_use]
    pub const fn control(&self) -> Handle {
        self.control
    }

    pub fn post(&self, message: &ToWorker) {
        self.endpoint.post(&message.encode());
    }

    pub fn post_wire(&self, wire: &host_core::Wire) {
        self.endpoint.post(wire);
    }

    pub fn terminate(&self) {
        self.endpoint.terminate();
    }

    #[must_use]
    pub fn seen(&self) -> Vec<FromWorker> {
        self.seen.borrow().clone()
    }

    #[must_use]
    pub fn outcome(&self) -> Outcome {
        Outcome { messages: self.seen() }
    }

    pub async fn until(&self, milliseconds: f64, done: impl Fn(&FromWorker) -> bool) -> Result<(), String> {
        if self.seen.borrow().iter().any(&done) {
            return Ok(());
        }
        let feed = self.feed.clone();
        let tag = once(move |_| feed.push(Item::Timeout));
        let timer = abi::start_timer(milliseconds, tag, NO_TOKEN);
        let result = self.collect(milliseconds, &done).await;
        abi::clear_timer(timer);
        result
    }

    async fn collect(&self, milliseconds: f64, done: &impl Fn(&FromWorker) -> bool) -> Result<(), String> {
        loop {
            match self.items.next().await {
                Item::Timeout => return Err(format!("nothing arrived within {milliseconds} ms")),
                Item::Failure(text) => return Err(text),
                Item::Message(message) => {
                    let finished = done(&message);
                    self.seen.borrow_mut().push(message);
                    if finished {
                        return Ok(());
                    }
                }
            }
        }
    }

    pub async fn ready(&self) -> Result<(), String> {
        self.until(DEADLINE_MS, |message| matches!(message, FromWorker::Ready)).await
    }

    pub fn boot(&self, boot: &Boot, kernel: &Kernel) -> Result<(), String> {
        let module = kernel.module()?;
        self.boot_from(boot, KernelSource::Module(module.into_handle()));
        Ok(())
    }

    pub fn boot_bytes(&self, boot: &Boot, bytes: &[u8]) {
        let buffer = abi::new_buffer(bytes.len());
        abi::copy_from_memory(buffer, 0, js::OWN_MEMORY, bytes);
        self.boot_from(boot, KernelSource::Bytes(buffer));
    }

    fn boot_from(&self, boot: &Boot, kernel: KernelSource) {
        let spec = BootSpec {
            kernel,
            layers: boot.layers.clone(),
            disks: boot.disks.clone(),
            net_servers: None,
            memory_mib: boot.memory_mib,
            fallback_mib: boot.fallbacks.clone(),
            cpus: boot.cpus,
            display: boot.display,
            shared: self.control,
            console: boot.console,
            sound: None,
        };
        self.post(&ToWorker::Boot(Box::new(spec)));
    }

    pub async fn run(boot: &Boot, kernel: &Kernel) -> Result<Outcome, String> {
        let machine = Self::spawn()?;
        let result = machine.run_on(boot, kernel).await;
        machine.terminate();
        result.map(|()| machine.outcome())
    }

    async fn run_on(&self, boot: &Boot, kernel: &Kernel) -> Result<(), String> {
        self.ready().await?;
        self.boot(boot, kernel)?;
        self.until(DEADLINE_MS, |message| {
            matches!(message, FromWorker::Exit(_) | FromWorker::BootError { .. })
        })
        .await
    }
}
