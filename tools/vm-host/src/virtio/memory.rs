use std::sync::atomic::Ordering;

use device_kit::{GuestFault, Host};
use device_virtio::Memory;

use crate::link::DeviceLink;

#[derive(Debug)]
pub struct VirtioMemory {
    link: DeviceLink,
}

impl VirtioMemory {
    #[must_use]
    pub fn new(link: DeviceLink) -> Self {
        Self { link }
    }
}

impl Host for VirtioMemory {
    fn write_guest(&mut self, address: u64, bytes: &[u8]) -> Result<(), GuestFault> {
        self.link.write_guest(address, bytes)
    }

    fn read_guest(&mut self, address: u64, target: &mut [u8]) -> Result<(), GuestFault> {
        self.link.read_guest(address, target)
    }

    fn raise(&mut self) {
        self.link.raise();
    }

    fn import_failed(&mut self) -> bool {
        false
    }
}

impl Memory for VirtioMemory {
    fn size(&self) -> u64 {
        self.link.guest().len() as u64
    }

    fn load_index(&mut self, address: u64) -> Result<u16, GuestFault> {
        Ok(self.link.guest().half_word(address)?.load(Ordering::Acquire))
    }

    fn store_index(&mut self, address: u64, value: u16) -> Result<(), GuestFault> {
        self.link.guest().half_word(address)?.store(value, Ordering::Release);
        Ok(())
    }
}
