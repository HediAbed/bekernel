use std::rc::Rc;

use device_kit::{GuestFault, Host, guest_offset};
use device_virtio::Memory;
use host_core::Guest;

use crate::abi;
use crate::platform::BrowserPlatform;

const INDEX_BYTES: usize = 2;

#[derive(Debug, Clone)]
pub struct PlatformMemory {
    platform: Rc<BrowserPlatform>,
    line: u32,
}

impl PlatformMemory {
    #[must_use]
    pub const fn new(platform: Rc<BrowserPlatform>, line: u32) -> Self {
        Self { platform, line }
    }

    fn index_offset(&self, address: u64) -> Result<usize, GuestFault> {
        let start = guest_offset(address, INDEX_BYTES, self.platform.size())?;
        if start.is_multiple_of(INDEX_BYTES) {
            Ok(start)
        } else {
            Err(GuestFault { address, length: INDEX_BYTES })
        }
    }
}

impl Host for PlatformMemory {
    fn write_guest(&mut self, address: u64, bytes: &[u8]) -> Result<(), GuestFault> {
        self.platform.host(Some(self.line)).write_guest(address, bytes)
    }

    fn read_guest(&mut self, address: u64, target: &mut [u8]) -> Result<(), GuestFault> {
        self.platform.host(Some(self.line)).read_guest(address, target)
    }

    fn raise(&mut self) {
        self.platform.host(Some(self.line)).raise();
    }

    fn import_failed(&mut self) -> bool {
        false
    }
}

impl Memory for PlatformMemory {
    fn size(&self) -> u64 {
        self.platform.size()
    }

    fn load_index(&mut self, address: u64) -> Result<u16, GuestFault> {
        Ok(abi::load_half(self.platform.guest_memory(), self.index_offset(address)?))
    }

    fn store_index(&mut self, address: u64, value: u16) -> Result<(), GuestFault> {
        abi::store_half(self.platform.guest_memory(), self.index_offset(address)?, value);
        Ok(())
    }
}
