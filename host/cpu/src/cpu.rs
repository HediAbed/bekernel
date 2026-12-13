use std::cell::RefCell;
use std::rc::Rc;

use device_wasi::{Wasi, WasiError, status};
use host_browser::abi::{self, Bridge};
use host_browser::{
    BrowserJit, BrowserPlatform, BrowserRing, GuestClock, Handle, StackEvent, WasiPlatform, WasiSinks,
    describe_error, on,
};
use host_core::{ConsoleWriter, IPI_STOP, JitHost, MessageKind, Notice, Secondary, clock_time_get, cpu_text};

const WORD_SHIFT: u32 = 2;

#[derive(Debug)]
struct Session {
    secondary: Secondary,
    console: Option<ConsoleWriter<BrowserRing>>,
    bridge: Option<Bridge>,
    irq_word: u32,
    cpus: u32,
    init_flag: u32,
}

impl Default for Session {
    fn default() -> Self {
        Self { secondary: Secondary::new(0), console: None, bridge: None, irq_word: 0, cpus: 0, init_flag: 0 }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Boot {
    pub module: Handle,
    pub memory: Handle,
    pub console: Handle,
    pub cpu: u32,
    pub cpus: u32,
    pub init_flag: u32,
    pub irq_word: u32,
}

#[derive(Debug)]
pub struct Cpu {
    pub(crate) platform: Rc<BrowserPlatform>,
    pub(crate) jit: JitHost<BrowserJit>,
    wasi: Wasi,
    session: RefCell<Session>,
    pub(crate) stacks_tag: u32,
}

thread_local! {
    static CPU: Cpu = Cpu::new();
}

pub fn with_cpu<T>(action: impl FnOnce(&Cpu) -> T) -> T {
    CPU.with(action)
}

fn log_jit_line(line: &str) {
    with_cpu(|cpu| cpu.log(line));
}

pub const fn word_index(address: u32) -> usize {
    (address >> WORD_SHIFT) as usize
}

impl Cpu {
    fn new() -> Self {
        let platform = Rc::new(BrowserPlatform::default());
        let jit = JitHost::new(BrowserJit::new(Rc::clone(&platform), log_jit_line));
        abi::watch_collection(on(|_| with_cpu(|cpu| cpu.jit.collected())));
        Self {
            platform,
            jit,
            wasi: Wasi::default(),
            session: RefCell::new(Session::default()),
            stacks_tag: on(|event| with_cpu(|cpu| cpu.on_stack_event(event))),
        }
    }

    pub fn begin(&self, boot: Boot) {
        *self.session.borrow_mut() = Session {
            secondary: Secondary::new(boot.cpu),
            irq_word: boot.irq_word,
            cpus: boot.cpus,
            init_flag: boot.init_flag,
            ..Session::default()
        };
    }

    pub fn attach(&self, bridge: Bridge, console: ConsoleWriter<BrowserRing>) {
        let mut session = self.session.borrow_mut();
        session.bridge = Some(bridge);
        session.console = Some(console);
    }

    pub fn cpu_count(&self) -> u32 {
        self.session.borrow().cpus
    }

    pub fn init_flag(&self) -> u32 {
        self.session.borrow().init_flag
    }

    pub fn log(&self, line: &str) {
        let text = cpu_text(self.session.borrow().secondary.cpu(), line);
        abi::post_cpu_bytes(MessageKind::Log, text.as_bytes());
    }

    pub fn fatal(&self, text: &str) {
        let notice = self.session.borrow().secondary.fatal(text);
        self.announce(&notice);
    }

    pub fn trap_text(&self, text: &str) {
        let notice = self.session.borrow().secondary.trap(text);
        if let Some(notice) = notice {
            self.announce(&notice);
        }
    }

    pub fn trap(&self, error: Handle) {
        let text = describe_error(error);
        abi::release(error);
        self.trap_text(&text);
    }

    pub fn exit(&self, code: i32) {
        let notice = self.session.borrow().secondary.exit(code);
        if let Some(notice) = notice {
            self.announce(&notice);
        }
    }

    pub fn unsupported(&self, name: Handle) {
        let call = abi::error_string_of(name);
        abi::release(name);
        self.fatal(&format!("the kernel called {call}, which only CPU 0's host serves"));
    }

    fn announce(&self, notice: &Notice) {
        match notice {
            Notice::Exit(code) => abi::post_cpu_code(notice.kind(), *code),
            Notice::Trap(text) | Notice::Fatal(text) => abi::post_cpu_bytes(notice.kind(), text.as_bytes()),
        }
        if !matches!(notice, Notice::Fatal(_)) {
            abi::close_stacks();
        }
        self.stop_cpu_zero();
    }

    fn stop_cpu_zero(&self) {
        let session = self.session.borrow();
        if let (Some(bridge), true) = (session.bridge, session.irq_word != 0) {
            bridge.guest_raise(session.irq_word as usize, IPI_STOP);
        }
    }

    pub fn on_stack_event(&self, event: host_browser::Event) {
        match StackEvent::decode(event) {
            Some(StackEvent::Returned) => self.trap_text("task returned from ret_from_fork"),
            Some(StackEvent::Trapped(error) | StackEvent::StartFailed(error)) => self.trap(error),
            Some(StackEvent::UnknownTask(task)) => {
                self.trap_text(&format!("switch to unknown task 0x{task:x}"));
            }
            Some(StackEvent::Started) => self.trap_text(&format!("{} returned", host_core::SECONDARY_ENTRY)),
            None => {}
        }
    }

    pub fn wasi_status(
        &self,
        action: impl FnOnce(&Wasi, &mut WasiPlatform<'_, Self>) -> Result<(), WasiError>,
    ) -> u32 {
        let mut platform = WasiPlatform::new(&self.platform, self);
        status(action(&self.wasi, &mut platform))
    }

    pub fn clock_time_get(&self, id: u32, time: u32) -> u32 {
        u32::from(clock_time_get(&mut GuestClock::of(&self.platform), id, time))
    }

    pub fn dump_stack(&self, buffer: u64, max: u64) {
        let capacity = u32::try_from(max).unwrap_or(u32::MAX);
        if capacity == 0 {
            return;
        }
        abi::dump_stack(self.platform.guest_memory(), u32::try_from(buffer).unwrap_or_default(), capacity);
    }
}

impl WasiSinks for Cpu {
    fn console_write(&self, address: u32, length: u32) {
        let session = self.session.borrow();
        if let Some(console) = &session.console {
            console.write(
                usize::try_from(address).unwrap_or_default(),
                usize::try_from(length).unwrap_or_default(),
            );
        }
    }

    fn stderr_write(&self, bytes: &[u8]) {
        abi::post_cpu_bytes(MessageKind::Err, bytes);
    }
}
