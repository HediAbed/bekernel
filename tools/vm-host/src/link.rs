use std::sync::Arc;

use device_kit::{GuestFault, Host};

use crate::abi::GuestMemory;
use crate::interrupts::Interrupts;

#[derive(Debug, Clone)]
pub struct DeviceLink {
    guest: GuestMemory,
    interrupts: Arc<Interrupts>,
    line: Option<u32>,
}

impl DeviceLink {
    #[must_use]
    pub fn new(guest: GuestMemory, interrupts: Arc<Interrupts>, line: Option<u32>) -> Self {
        Self { guest, interrupts, line }
    }

    #[must_use]
    pub fn guest(&self) -> &GuestMemory {
        &self.guest
    }
}

impl Host for DeviceLink {
    fn write_guest(&mut self, address: u64, bytes: &[u8]) -> Result<(), GuestFault> {
        self.guest.write(address, bytes)
    }

    fn read_guest(&mut self, address: u64, target: &mut [u8]) -> Result<(), GuestFault> {
        self.guest.read(address, target)
    }

    fn raise(&mut self) {
        if let Some(line) = self.line {
            self.interrupts.raise(line);
        }
    }

    fn import_failed(&mut self) -> bool {
        false
    }
}
