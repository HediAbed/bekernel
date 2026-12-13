mod boot;
mod server;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use host_browser::{Endpoint, executor};
use host_core::{DisplaySize, FromWorker, OutputBatch, Runtime, ToWorker, Wire};

use crate::abi::with_machine;
use crate::kernel::{Kernel, request_sync, with_kernel};
use crate::shared::platform;

const SYNC_TIMEOUT_MS: u64 = 3000;
const FLUSH_DELAY_MS: u64 = 0;

thread_local! {
    static WORKER: RefCell<Option<Rc<Worker>>> = const { RefCell::new(None) };
}

pub struct Worker {
    endpoint: Cell<Option<Endpoint>>,
    output: RefCell<OutputBatch>,
    server: RefCell<Option<Rc<server::Server>>>,
    booting: Cell<bool>,
    live: Cell<bool>,
    display: Cell<Option<host_core::SizeRequest>>,
}

impl std::fmt::Debug for Worker {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Worker")
    }
}

pub fn start() {
    let worker = Rc::new(Worker {
        endpoint: Cell::new(None),
        output: RefCell::new(OutputBatch::default()),
        server: RefCell::new(None),
        booting: Cell::new(false),
        live: Cell::new(false),
        display: Cell::new(None),
    });
    WORKER.with_borrow_mut(|slot| *slot = Some(Rc::clone(&worker)));
    let (received, failed) = (Rc::clone(&worker), Rc::clone(&worker));
    let endpoint = Endpoint::current(
        ToWorker::shape,
        Rc::new(move |wire| received.receive(&wire)),
        Rc::new(move |failure| failed.log(&format!("[host] {}", failure.described))),
    );
    worker.endpoint.set(Some(endpoint));
    worker.connect_links();
    worker.post(&FromWorker::Ready);
}

impl Worker {
    pub fn post(&self, message: &FromWorker) {
        if let Some(endpoint) = self.endpoint.get() {
            endpoint.post(&message.encode());
        }
    }

    pub fn log(&self, text: &str) {
        self.post(&FromWorker::Log(text.to_owned()));
    }

    fn connect_links(self: &Rc<Self>) {
        let (log, errors) = (Rc::clone(self), Rc::clone(self));
        let (text, sent) = (Rc::clone(self), Rc::clone(self));
        with_machine(|machine| {
            machine.connect_host(
                Rc::new(move |_, line| log.log(line)),
                Rc::new(move |index, message| {
                    errors.post(&FromWorker::DiskError(host_core::DiskFailure {
                        index,
                        message: message.to_owned(),
                    }));
                }),
            );
            machine.enable_clipboard(
                Rc::new(move |_, copied| text.post(&FromWorker::ClipboardText(copied.to_owned()))),
                Rc::new(move |id, error| {
                    sent.post(&FromWorker::ClipboardSent { id, error: error.to_owned() });
                }),
            );
        });
    }

    fn receive(self: &Rc<Self>, wire: &Wire) {
        match ToWorker::decode(wire) {
            Ok(ToWorker::Boot(spec)) => self.begin_boot(*spec),
            Ok(ToWorker::Sync) => self.sync(),
            Ok(ToWorker::DisplaySize { size, hotplug }) => self.resize(size, hotplug),
            Ok(ToWorker::Kick) => self.kick(),
            Ok(ToWorker::JitStats) => self.jit_stats(),
            Ok(ToWorker::Clipboard { id, text }) => with_machine(|machine| machine.clipboard_send(id, &text)),
            Err(error) => {
                self.log(&format!("[host] the kernel worker received an invalid message: {error}"));
            }
        }
    }

    fn begin_boot(self: &Rc<Self>, spec: host_core::BootSpec) {
        if self.booting.replace(true) {
            return;
        }
        let worker = Rc::clone(self);
        executor().spawn(boot::run(worker, spec));
        executor().run();
    }

    fn kick(&self) {
        let server = self.server.borrow().clone();
        if let Some(server) = server {
            server.kicked();
        }
    }

    fn jit_stats(&self) {
        self.log(&with_kernel(Kernel::jit_stats_line));
    }

    fn resize(&self, size: host_core::SizeRequest, hotplug: bool) {
        self.display.set(Some(size));
        if !self.live.get() || with_kernel(Kernel::is_over) {
            return;
        }
        let rounded = DisplaySize { width: size.width, height: size.height };
        with_machine(|machine| machine.screen().resize(rounded, size.dpi, hotplug));
    }

    fn sync(&self) {
        if self.live.get() {
            request_sync(SYNC_TIMEOUT_MS, Rc::new(|_, _| ()));
        }
    }

    pub fn write_output(self: &Rc<Self>, address: u32, length: u32) {
        let platform = platform();
        let bytes = platform.read_bytes(
            platform.guest_memory(),
            usize::try_from(address).unwrap_or_default(),
            usize::try_from(length).unwrap_or_default(),
        );
        if self.output.borrow_mut().push(bytes) {
            let worker = Rc::clone(self);
            let elapsed = platform.sleep(FLUSH_DELAY_MS);
            executor().spawn(async move {
                elapsed.await;
                worker.flush_output();
            });
        }
    }

    pub fn flush_output(&self) {
        let bytes = self.output.borrow_mut().take();
        if let Some(bytes) = bytes {
            self.post(&FromWorker::Output(bytes));
        }
    }

    pub fn go_live(&self, server: Rc<server::Server>) {
        *self.server.borrow_mut() = Some(server);
        self.live.set(true);
    }

    pub fn detach_server(&self) {
        let server = self.server.borrow_mut().take();
        if let Some(server) = server {
            server.detach();
        }
    }
}
