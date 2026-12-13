mod boot;
mod cpus;
mod idle;
mod image;
mod sync;
mod wasi;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use device_wasi::Wasi;
use host_browser::{
    BrowserJit, BrowserPlatform, BrowserRing, Handle, StackEvent, abi, describe_error, error_reason, on,
};
use host_core::{
    COUNTER_BYTES, ConsoleWriter, CounterSnapshot, ExitResult, JitHost, Lifecycle, Report, Runtime,
};

pub use boot::{BootRequest, start as start_boot};
pub use image::{has_boot_sections, load_module};
pub use sync::request_sync;

use crate::abi::with_machine;
use crate::kernel::idle::Idle;
use crate::shared::platform;

const WORD_SHIFT: u32 = 2;

thread_local! {
    static KERNEL: Kernel = Kernel::new();
}

pub fn with_kernel<T>(action: impl FnOnce(&Kernel) -> T) -> T {
    KERNEL.with(action)
}

pub fn raise_line(line: u32) {
    with_kernel(|kernel| kernel.raise(line));
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    Memory { mib: u32, requested_mib: u32, failures: Vec<String> },
    Instantiate,
    Start,
}

pub type ExitHook = Rc<dyn Fn(&ExitResult, Option<Handle>)>;

#[derive(Clone)]
pub struct Hooks {
    pub write: Rc<dyn Fn(u32, u32)>,
    pub stage: Rc<dyn Fn(Stage)>,
    pub exit: ExitHook,
    pub failed: Rc<dyn Fn(&str)>,
}

pub trait Poller: std::fmt::Debug {
    fn poll(&self);
    fn idle(&self) -> bool;
    fn awake(&self);
}

impl std::fmt::Debug for Hooks {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Hooks")
    }
}

#[derive(Debug, Default)]
struct Session {
    module: Option<Handle>,
    memory: Option<Handle>,
    instance: Option<Handle>,
    shared: bool,
    irq_word: Option<usize>,
    initrd: Option<(Handle, usize)>,
    console: Option<ConsoleWriter<BrowserRing>>,
    cpus: u32,
    ring: Option<Handle>,
    init_flag: u32,
    secondaries: Vec<Handle>,
    short_word: Option<Handle>,
    watching: bool,
}

#[derive(Debug, Clone, Copy)]
struct Tags {
    stacks: u32,
    idle: u32,
    watch: u32,
    timer: u32,
    cpus: u32,
}

#[derive(Debug)]
pub struct Kernel {
    platform: Rc<BrowserPlatform>,
    hooks: RefCell<Option<Hooks>>,
    poller: RefCell<Option<Rc<dyn Poller>>>,
    life: RefCell<Lifecycle>,
    wasi: RefCell<Option<Rc<Wasi>>>,
    jit: JitHost<BrowserJit>,
    session: RefCell<Session>,
    idle: RefCell<Option<Idle>>,
    tickets: Cell<u32>,
    idles: Cell<u64>,
    wait_async: Cell<Option<bool>>,
    tags: Tags,
}

fn register_tags() -> Tags {
    Tags {
        stacks: on(|event| with_kernel(|kernel| kernel.on_stack_event(event))),
        idle: on(|event| with_kernel(|kernel| kernel.on_idle_event(event))),
        timer: on(|event| with_kernel(|kernel| kernel.on_timer_event(event))),
        watch: on(|event| with_kernel(|kernel| kernel.on_watch_event(event))),
        cpus: on(|event| with_kernel(|kernel| kernel.on_cpu_event(event))),
    }
}

fn log_jit_line(line: &str) {
    platform().log(line);
}

impl Kernel {
    fn new() -> Self {
        let platform = platform();
        let jit = JitHost::new(BrowserJit::new(Rc::clone(&platform), log_jit_line));
        abi::watch_collection(on(|_| with_kernel(|kernel| kernel.jit.collected())));
        Self {
            platform,
            hooks: RefCell::new(None),
            poller: RefCell::new(None),
            life: RefCell::new(Lifecycle::default()),
            wasi: RefCell::new(None),
            jit,
            session: RefCell::new(Session::default()),
            idle: RefCell::new(None),
            tickets: Cell::new(0),
            idles: Cell::new(0),
            wait_async: Cell::new(None),
            tags: register_tags(),
        }
    }

    pub fn connect(&self, hooks: Hooks) {
        *self.hooks.borrow_mut() = Some(hooks);
    }

    fn hooks(&self) -> Option<Hooks> {
        self.hooks.borrow().clone()
    }

    pub fn poller(&self) -> Option<Rc<dyn Poller>> {
        self.poller.borrow().clone()
    }

    pub fn attach_irq_word(&self, address: u32) {
        self.session.borrow_mut().irq_word = Some(word_index(address));
    }

    pub fn set_poller(&self, poller: Option<Rc<dyn Poller>>) {
        *self.poller.borrow_mut() = poller;
    }

    pub fn is_over(&self) -> bool {
        self.life.borrow().is_over()
    }

    pub fn is_idle(&self) -> bool {
        self.idle.borrow().is_some()
    }

    pub fn has_irq_word(&self) -> bool {
        self.session.borrow().irq_word.is_some()
    }

    pub fn activity(&self) -> f64 {
        #[expect(clippy::cast_precision_loss)]
        let idles = self.idles.get() as f64;
        idles + abi::stack_activity()
    }

    pub fn log(&self, line: &str) {
        self.platform.log(line);
    }

    pub fn jit_stats_line(&self) -> String {
        let memory = self.platform.guest_memory();
        let word = |address: u64| {
            let bytes = self.platform.read_bytes(memory, usize::try_from(address).ok()?, COUNTER_BYTES);
            Some(u64::from_le_bytes(bytes.try_into().ok()?))
        };
        self.jit.counters(word).unwrap_or_else(CounterSnapshot::empty).line()
    }

    fn stage(&self, stage: Stage) {
        if let Some(hooks) = self.hooks() {
            (hooks.stage)(stage);
        }
    }

    fn fail_boot(&self, message: &str) {
        if let Some(hooks) = self.hooks() {
            (hooks.failed)(message);
        }
    }

    fn set_irq_bits(&self, bits: i32) {
        let (word, memory) = (self.session.borrow().irq_word, self.platform.guest_memory());
        if let Some(word) = word {
            abi::or_bits(memory, word, bits);
        }
    }

    pub fn clear_irq_bits(&self, bits: i32) {
        let (word, memory) = (self.session.borrow().irq_word, self.platform.guest_memory());
        if let Some(word) = word {
            abi::and_bits(memory, word, !bits);
        }
    }

    pub fn raise_bits(&self, bits: i32) {
        self.set_irq_bits(bits);
        self.wake();
    }

    pub fn raise(&self, line: u32) {
        if !self.is_over() {
            self.set_irq_bits(1 << line);
        }
        self.wake();
    }

    pub fn wake(&self) {
        let idle = self.idle.borrow_mut().take();
        if let Some(idle) = idle {
            self.finish_idle(idle);
        }
    }

    pub fn stop(&self, code: Option<i32>, reason: Option<&str>) {
        let report = self.life.borrow_mut().stop(code, reason);
        self.apply(report, None);
        self.wake();
    }

    pub fn fatal(&self, message: &str) {
        let report = self.life.borrow_mut().fatal(message);
        self.apply(report, None);
    }

    pub fn trap(&self, error: Handle) {
        let described = describe_error(error);
        let reason = error_reason(error);
        let report = self.life.borrow_mut().trap(&described, &reason);
        self.apply(report, Some(error));
    }

    pub fn trap_text(&self, text: &str) {
        let report = self.life.borrow_mut().trap(text, text);
        self.apply(report, None);
    }

    pub fn wasi_exit(&self, code: i32) {
        let report = self.life.borrow_mut().wasi_exit(code);
        self.apply(report, None);
    }

    fn apply(&self, report: Report, error: Option<Handle>) {
        if let Some(line) = report.log {
            self.platform.log(&line);
        }
        if let Some(result) = report.result {
            self.finish(&result, error);
        } else if let Some(error) = error {
            abi::release(error);
        }
    }

    fn finish(&self, result: &ExitResult, error: Option<Handle>) {
        abi::close_stacks();
        with_machine(crate::machine::Machine::close_links);
        let secondaries = std::mem::take(&mut self.session.borrow_mut().secondaries);
        for endpoint in secondaries {
            abi::terminate_cpu(endpoint);
        }
        if let Some(hooks) = self.hooks() {
            (hooks.exit)(result, error);
        }
    }

    pub fn console_write(&self, address: u32, length: u32) {
        let session = self.session.borrow();
        if let Some(ring) = &session.console {
            let (address, length) =
                (usize::try_from(address).unwrap_or_default(), usize::try_from(length).unwrap_or_default());
            ring.write(address, length);
        } else if let Some(hooks) = self.hooks() {
            (hooks.write)(address, length);
        }
    }

    pub fn read_initrd(&self, position: u64, address: u32, length: u32) {
        let Some((initrd, size)) = self.session.borrow().initrd else { return };
        let start = usize::try_from(position).unwrap_or(usize::MAX).min(size);
        let end = start.saturating_add(usize::try_from(length).unwrap_or(usize::MAX)).min(size);
        let target = usize::try_from(address).unwrap_or_default();
        abi::copy_between(self.platform.guest_memory(), target, initrd, start, end - start);
    }

    pub fn dump_stack(&self, buffer: u64, max: u64) {
        let capacity = u32::try_from(max).unwrap_or(u32::MAX);
        if capacity == 0 {
            return;
        }
        abi::dump_stack(self.platform.guest_memory(), u32::try_from(buffer).unwrap_or_default(), capacity);
    }

    pub fn on_stack_event(&self, event: host_browser::Event) {
        match StackEvent::decode(event) {
            Some(StackEvent::Returned) => self.fatal("task returned from ret_from_fork"),
            Some(StackEvent::Trapped(error) | StackEvent::StartFailed(error)) => self.trap(error),
            Some(StackEvent::UnknownTask(task)) => self.fatal(&format!("switch to unknown task 0x{task:x}")),
            Some(StackEvent::Started) => self.fatal("_start returned"),
            None => {}
        }
    }
}

pub const fn word_index(address: u32) -> usize {
    (address >> WORD_SHIFT) as usize
}

pub fn byte_address(word: usize) -> u32 {
    u32::try_from(word << WORD_SHIFT).unwrap_or_default()
}
