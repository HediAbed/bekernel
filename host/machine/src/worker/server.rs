use std::rc::Rc;

use host_browser::{BrowserControl, Handle};
use host_core::{ControlReader, EvdevEvent};

use crate::abi::with_machine;
use crate::kernel::{Kernel, Poller, with_kernel};

#[derive(Debug)]
pub struct Server {
    reader: ControlReader<BrowserControl>,
}

impl Server {
    pub fn attach(shared: Handle, own: Handle) -> Rc<Self> {
        let server = Rc::new(Self { reader: ControlReader::new(BrowserControl::new(shared, own)) });
        let poller: Rc<dyn Poller> = server.clone();
        with_kernel(|kernel| kernel.set_poller(Some(poller)));
        server.reader.attach(with_kernel(Kernel::is_idle));
        server.drain(false);
        server
    }

    pub fn detach(&self) {
        with_kernel(|kernel| kernel.set_poller(None));
        self.reader.detach();
    }

    pub fn kicked(&self) {
        self.reader.kicked(with_kernel(Kernel::is_idle));
        self.drain(false);
    }

    fn drain(&self, running: bool) {
        self.reader.begin_drain();
        self.reader
            .drain_events(|event: EvdevEvent| with_machine(|machine| machine.input_command(event.command())));
        self.reader.serve_frames(|| {
            let activity = with_kernel(Kernel::activity);
            with_machine(|machine| machine.screen().serve(running, activity))
        });
    }
}

impl Poller for Server {
    fn poll(&self) {
        if self.reader.needs_drain() {
            self.drain(true);
        }
    }

    fn idle(&self) -> bool {
        let busy = self.reader.idle();
        if busy {
            self.drain(true);
        }
        busy
    }

    fn awake(&self) {
        self.reader.awake();
    }
}
