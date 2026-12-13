use host_browser::abi::{self, CpuStart};
use host_browser::js::Js;
use host_browser::{Event, Handle, describe_error};
use host_core::{MessageKind, NOT_SUPPORTED};

use super::Kernel;

const STARTED: i32 = 0;

impl Kernel {
    pub fn cpu_count(&self) -> u32 {
        self.session.borrow().cpus
    }

    pub fn init_flag(&self) -> u32 {
        self.session.borrow().init_flag
    }

    pub fn start_cpu(&self, cpu: u32, idle: u64) -> i32 {
        let session = self.session.borrow();
        let (Some(console), Some(module), Some(memory)) =
            (session.console.as_ref().and(session.ring), session.module, session.memory)
        else {
            return NOT_SUPPORTED;
        };
        if cpu < 1 || cpu >= session.cpus || self.is_over() {
            return NOT_SUPPORTED;
        }
        let start = CpuStart {
            tag: self.tags.cpus,
            cpu,
            idle,
            module,
            memory,
            cpus: session.cpus,
            init_flag: session.init_flag,
            irq_word: session.irq_word.map_or(0, super::byte_address),
            console,
        };
        drop(session);
        match abi::spawn_cpu(start) {
            Ok(endpoint) => {
                self.session.borrow_mut().secondaries.push(endpoint);
                STARTED
            }
            Err(error) => {
                let message = abi::error_message_of(error);
                abi::release(error);
                self.log(&format!("[host] cannot start CPU {cpu}: {message}"));
                NOT_SUPPORTED
            }
        }
    }

    pub fn on_cpu_event(&self, event: Event) {
        if event.failed {
            let error = abi::failure_of(event.value(), event.extra);
            let described = describe_error(error);
            abi::release(error);
            self.fatal(&format!("CPU {}: {described}", abi::failure_cpu(event.extra)));
            return;
        }
        let Some(data) = abi::event_data(event.value()) else { return };
        let kind = abi::cpu_message_kind_of(data.handle());
        self.handle_cpu_message(data.handle(), kind);
    }

    fn handle_cpu_message(&self, message: Handle, kind: Option<MessageKind>) {
        let text = || abi::cpu_message_text_of(message);
        match kind {
            Some(MessageKind::Err) => self.life.borrow_mut().keep_stderr(text().as_bytes()),
            Some(MessageKind::Log) => self.log(&text()),
            Some(MessageKind::Exit) => {
                self.wasi_exit(abi::cpu_message_code_of(message));
                self.wake();
            }
            Some(MessageKind::Fatal) => {
                self.fatal(&text());
                self.wake();
            }
            Some(MessageKind::Trap) => {
                self.trap_text(&text());
                self.wake();
            }
            Some(MessageKind::Running) | None => {}
        }
    }
}
