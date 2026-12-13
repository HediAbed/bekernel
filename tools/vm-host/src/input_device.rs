pub use host_core::InputCommand;
use host_core::InputPort;

use crate::link::DeviceLink;

#[derive(Debug)]
pub struct InputHostDevice {
    port: InputPort,
    link: DeviceLink,
}

impl InputHostDevice {
    #[must_use]
    pub fn new(link: DeviceLink) -> Self {
        Self { port: InputPort::new(true), link }
    }

    pub fn init(&mut self) -> i64 {
        self.port.init()
    }

    pub fn read(&mut self, address: u64, max: i64) -> i64 {
        self.port.read(&mut self.link, address, max)
    }

    pub fn set_open(&mut self, mask: u32) {
        self.port.set_open(&mut self.link, mask);
    }

    pub fn apply(&mut self, command: InputCommand) {
        self.port.apply(&mut self.link, command);
    }
}
