use device_kit::{GuestFault, Host};

use crate::memory::U32_BYTES;

const ARGV_ENTRY_BYTES: u64 = 4;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Arguments {
    entries: Vec<Vec<u8>>,
}

fn guest_pointer(address: u64, length: usize) -> Result<[u8; U32_BYTES], GuestFault> {
    u32::try_from(address).map(u32::to_le_bytes).map_err(|_| GuestFault { address, length })
}

impl Arguments {
    pub fn push(&mut self, argument: Vec<u8>) {
        self.entries.push(argument);
    }

    #[must_use]
    pub fn count(&self) -> u32 {
        u32::try_from(self.entries.len()).unwrap_or(u32::MAX)
    }

    #[must_use]
    pub fn total_bytes(&self) -> u32 {
        let lengths = self.entries.iter().map(|argument| u32::try_from(argument.len()).unwrap_or(u32::MAX));
        lengths.fold(0, u32::wrapping_add)
    }

    pub fn write_sizes(&self, host: &mut impl Host, count_at: u32, size_at: u32) -> Result<(), GuestFault> {
        host.write_guest(u64::from(count_at), &self.count().to_le_bytes())?;
        host.write_guest(u64::from(size_at), &self.total_bytes().to_le_bytes())
    }

    pub fn write_into(&self, host: &mut impl Host, table: u32, block: u32) -> Result<(), GuestFault> {
        let mut slot = u64::from(table);
        let mut cursor = u64::from(block);
        for argument in &self.entries {
            host.write_guest(slot, &guest_pointer(cursor, argument.len())?)?;
            host.write_guest(cursor, argument)?;
            slot += ARGV_ENTRY_BYTES;
            cursor += u64::try_from(argument.len()).unwrap_or(u64::MAX);
        }
        Ok(())
    }
}
