use crate::{GuestFault, Host, guest_offset};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeHost {
    pub memory: Vec<u8>,
    pub raised: usize,
    pub failing: bool,
}

impl FakeHost {
    #[must_use]
    pub fn with_memory(bytes: usize) -> Self {
        Self { memory: vec![0; bytes], raised: 0, failing: false }
    }

    fn offset(&self, address: u64, length: usize) -> Result<usize, GuestFault> {
        guest_offset(address, length, u64::try_from(self.memory.len()).unwrap_or(u64::MAX))
    }
}

impl Host for FakeHost {
    fn write_guest(&mut self, address: u64, bytes: &[u8]) -> Result<(), GuestFault> {
        let start = self.offset(address, bytes.len())?;
        self.memory[start..start + bytes.len()].copy_from_slice(bytes);
        Ok(())
    }

    fn read_guest(&mut self, address: u64, target: &mut [u8]) -> Result<(), GuestFault> {
        let start = self.offset(address, target.len())?;
        target.copy_from_slice(&self.memory[start..start + target.len()]);
        Ok(())
    }

    fn raise(&mut self) {
        self.raised += 1;
    }

    fn import_failed(&mut self) -> bool {
        self.failing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEMORY_BYTES: usize = 16;
    const INSIDE: u64 = 4;
    const PAST_THE_END: u64 = 14;

    #[test]
    fn keeps_what_the_device_wrote() {
        let mut host = FakeHost::with_memory(MEMORY_BYTES);
        host.write_guest(INSIDE, b"abc").unwrap();
        let mut read = [0; 3];
        host.read_guest(INSIDE, &mut read).unwrap();
        assert_eq!(&read, b"abc");
    }

    #[test]
    fn faults_outside_its_memory() {
        let mut host = FakeHost::with_memory(MEMORY_BYTES);
        let fault = GuestFault { address: PAST_THE_END, length: 3 };
        assert_eq!(host.write_guest(PAST_THE_END, b"abc"), Err(fault));
        assert_eq!(host.read_guest(PAST_THE_END, &mut [0; 3]), Err(fault));
        assert_eq!(host.write_guest(u64::MAX, b"a"), Err(GuestFault { address: u64::MAX, length: 1 }));
    }

    #[test]
    fn counts_raised_interrupts() {
        let mut host = FakeHost::with_memory(MEMORY_BYTES);
        host.raise();
        host.raise();
        assert_eq!(host.raised, 2);
    }
}
