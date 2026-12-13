use device_kit::{GuestFault, Host};

pub trait Memory: Host {
    fn size(&self) -> u64;
    fn load_index(&mut self, address: u64) -> Result<u16, GuestFault>;
    fn store_index(&mut self, address: u64, value: u16) -> Result<(), GuestFault>;
}

#[must_use]
pub fn contains(size: u64, address: u64, length: u64) -> bool {
    u128::from(address) + u128::from(length) <= u128::from(size)
}

pub fn read_bytes<const LENGTH: usize>(
    host: &mut impl Host,
    address: u64,
) -> Result<[u8; LENGTH], GuestFault> {
    let mut bytes = [0; LENGTH];
    host.read_guest(address, &mut bytes)?;
    Ok(bytes)
}

pub fn read_u16(host: &mut impl Host, address: u64) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(read_bytes(host, address)?))
}

#[cfg(any(test, feature = "fake"))]
pub mod fake {
    use device_kit::fake::FakeHost;
    use device_kit::{GuestFault, Host};

    use super::{Memory, contains};

    const INDEX_BYTES: usize = 2;
    const INDEX_BYTES_WIDE: u64 = 2;

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct FakeMemory(pub FakeHost);

    impl FakeMemory {
        #[must_use]
        pub fn with_size(bytes: usize) -> Self {
            Self(FakeHost::with_memory(bytes))
        }

        pub fn put_u16(&mut self, address: u64, value: u16) {
            self.write_guest(address, &value.to_le_bytes()).ok();
        }

        pub fn put_u32(&mut self, address: u64, value: u32) {
            self.write_guest(address, &value.to_le_bytes()).ok();
        }

        pub fn put_u64(&mut self, address: u64, value: u64) {
            self.write_guest(address, &value.to_le_bytes()).ok();
        }

        pub fn u16_at(&mut self, address: u64) -> u16 {
            super::read_u16(self, address).unwrap_or_default()
        }

        pub fn u32_at(&mut self, address: u64) -> u32 {
            u32::from_le_bytes(super::read_bytes(self, address).unwrap_or_default())
        }
    }

    impl Host for FakeMemory {
        fn write_guest(&mut self, address: u64, bytes: &[u8]) -> Result<(), GuestFault> {
            self.0.write_guest(address, bytes)
        }

        fn read_guest(&mut self, address: u64, target: &mut [u8]) -> Result<(), GuestFault> {
            self.0.read_guest(address, target)
        }

        fn raise(&mut self) {
            self.0.raise();
        }

        fn import_failed(&mut self) -> bool {
            self.0.import_failed()
        }
    }

    impl Memory for FakeMemory {
        fn size(&self) -> u64 {
            u64::try_from(self.0.memory.len()).unwrap_or(u64::MAX)
        }

        fn load_index(&mut self, address: u64) -> Result<u16, GuestFault> {
            let fault = GuestFault { address, length: INDEX_BYTES };
            if !contains(self.size(), address, INDEX_BYTES_WIDE) {
                return Err(fault);
            }
            super::read_u16(self, address)
        }

        fn store_index(&mut self, address: u64, value: u16) -> Result<(), GuestFault> {
            self.write_guest(address, &value.to_le_bytes())
        }
    }
}
