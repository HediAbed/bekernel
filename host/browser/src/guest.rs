use device_kit::{GuestFault, Host, guest_offset};

use crate::abi::{self, Bridge};
use host_core::Handle;

#[derive(Debug, Clone, Copy)]
pub struct Raise {
    pub notify: fn(u32),
    pub line: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct BrowserHost {
    own: Handle,
    guest: Handle,
    size: u64,
    raise: Option<Raise>,
    bridge: Option<Bridge>,
}

#[derive(Debug, Clone, Copy)]
pub struct GuestLink {
    pub own: Handle,
    pub guest: Handle,
    pub size: u64,
    pub bridge: Option<Bridge>,
}

impl BrowserHost {
    #[must_use]
    pub const fn new(link: GuestLink, raise: Option<Raise>) -> Self {
        Self { own: link.own, guest: link.guest, size: link.size, raise, bridge: link.bridge }
    }
}

impl Host for BrowserHost {
    fn write_guest(&mut self, address: u64, bytes: &[u8]) -> Result<(), GuestFault> {
        let start = guest_offset(address, bytes.len(), self.size)?;
        match self.bridge {
            Some(bridge) => bridge.own_to_guest(start, bytes),
            None => abi::copy_from_memory(self.guest, start, self.own, bytes),
        }
        Ok(())
    }

    fn read_guest(&mut self, address: u64, target: &mut [u8]) -> Result<(), GuestFault> {
        let start = guest_offset(address, target.len(), self.size)?;
        match self.bridge {
            Some(bridge) => bridge.guest_to_own(start, target),
            None => abi::copy_to_memory(self.own, target, self.guest, start),
        }
        Ok(())
    }

    fn raise(&mut self) {
        if let Some(raise) = self.raise {
            (raise.notify)(raise.line);
        }
    }

    fn import_failed(&mut self) -> bool {
        false
    }
}
