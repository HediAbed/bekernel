use std::cell::Cell;
use std::rc::Rc;

use host_browser::{BrowserConsoleReader, Handle, abi, executor, on};
use host_core::{ConsoleReader, ReaderStep};

const WAITING_WORD: usize = host_core::Control::Waiting.index();

pub struct ConsoleLoop {
    ring: Handle,
    reader: ConsoleReader<BrowserConsoleReader>,
    deliver: Rc<dyn Fn(Vec<u8>)>,
    stopped: Cell<bool>,
    armed: Cell<bool>,
    timer: Cell<Option<u32>>,
    wait_async: bool,
    tag: Cell<u32>,
}

impl std::fmt::Debug for ConsoleLoop {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ConsoleLoop")
    }
}

impl ConsoleLoop {
    pub fn start(ring: Handle, own: Handle, deliver: Rc<dyn Fn(Vec<u8>)>) -> Option<Rc<Self>> {
        let reader = ConsoleReader::new(BrowserConsoleReader::new(ring, own)).ok()?;
        let console = Rc::new(Self {
            ring,
            reader,
            deliver,
            stopped: Cell::new(false),
            armed: Cell::new(false),
            timer: Cell::new(None),
            wait_async: abi::has_wait_async(),
            tag: Cell::new(0),
        });
        let weak = Rc::downgrade(&console);
        console.tag.set(on(move |event| {
            if let Some(console) = weak.upgrade() {
                console.armed.set(false);
                console.timer.set(None);
                console.reader.settled(i32::try_from(event.extra).unwrap_or_default());
                console.run();
            }
        }));
        console.run();
        Some(console)
    }

    fn take(&self) -> bool {
        let Some(bytes) = self.reader.take() else { return false };
        (self.deliver)(bytes);
        true
    }

    fn run(self: &Rc<Self>) {
        if self.stopped.get() || self.armed.get() {
            return;
        }
        let delivered = self.take();
        match self.reader.step(delivered) {
            ReaderStep::Again => {
                let again = Rc::clone(self);
                executor().spawn(async move { again.run() });
            }
            ReaderStep::Wait(wait) => self.wait(wait),
        }
    }

    fn wait(&self, wait: host_core::ReaderWait) {
        self.armed.set(true);
        let token = u32::try_from(wait.mode).unwrap_or_default();
        if self.wait_async {
            abi::wait_word_async(self.ring, WAITING_WORD, wait.mode, wait.timeout_ms, self.tag.get(), token);
        } else {
            self.timer.set(Some(abi::start_timer(wait.fallback_ms, self.tag.get(), token)));
        }
    }

    pub fn finish(&self) {
        self.take();
        self.stopped.set(true);
        if let Some(timer) = self.timer.take() {
            abi::clear_timer(timer);
        }
        self.reader.kick();
        self.reader.close();
    }
}

pub fn ring_memory() -> Result<Handle, Handle> {
    abi::new_memory(host_core::console_ring_pages(), true)
}
