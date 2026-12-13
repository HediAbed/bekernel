use device_kit::Host;

use crate::error::WasiError;

pub trait Platform: Host {
    fn clock_ns(&mut self, clock: u32) -> u64;
    fn guest_bytes(&mut self) -> u64;
    fn console_write(&mut self, address: u32, length: u32);
    fn stderr_write(&mut self, address: u32, length: u32);
    fn stdin_queued(&mut self) -> u64;
    fn stdin_read(&mut self, address: u32, length: u32) -> u32;
    fn file_read(&mut self, file: u32, position: u64, address: u32, length: u32);
    fn random_fill(&mut self, target: &mut [u8]);
}

pub trait Checked: Platform {
    fn answered<T>(&mut self, value: T) -> Result<T, WasiError> {
        if self.import_failed() { Err(WasiError::ImportFailed) } else { Ok(value) }
    }

    fn checked_clock_ns(&mut self, clock: u32) -> Result<u64, WasiError> {
        let nanoseconds = self.clock_ns(clock);
        self.answered(nanoseconds)
    }

    fn checked_guest_bytes(&mut self) -> Result<u64, WasiError> {
        let bytes = self.guest_bytes();
        self.answered(bytes)
    }

    fn checked_console_write(&mut self, address: u32, length: u32) -> Result<(), WasiError> {
        self.console_write(address, length);
        self.answered(())
    }

    fn checked_stderr_write(&mut self, address: u32, length: u32) -> Result<(), WasiError> {
        self.stderr_write(address, length);
        self.answered(())
    }

    fn checked_stdin_queued(&mut self) -> Result<u64, WasiError> {
        let queued = self.stdin_queued();
        self.answered(queued)
    }

    fn checked_stdin_read(&mut self, address: u32, length: u32) -> Result<u32, WasiError> {
        let read = self.stdin_read(address, length);
        self.answered(read)
    }

    fn checked_file_read(
        &mut self,
        file: u32,
        position: u64,
        address: u32,
        length: u32,
    ) -> Result<(), WasiError> {
        self.file_read(file, position, address, length);
        self.answered(())
    }

    fn checked_random_fill(&mut self, target: &mut [u8]) -> Result<(), WasiError> {
        self.random_fill(target);
        self.answered(())
    }
}

impl<T: Platform> Checked for T {}
