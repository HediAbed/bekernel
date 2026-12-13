use device_wasi::{Wasi, WasiError, status};
use host_browser::{GuestClock, WasiPlatform, WasiSinks, suspend_forever};
use host_core::{CLOCK_REALTIME, CLOCK_THREAD_CPUTIME, clock_time_get};

use super::Kernel;

pub type KernelWasi<'a> = WasiPlatform<'a, Kernel>;

impl WasiSinks for Kernel {
    fn console_write(&self, address: u32, length: u32) {
        Kernel::console_write(self, address, length);
    }

    fn stderr_write(&self, bytes: &[u8]) {
        self.life.borrow_mut().keep_stderr(bytes);
    }

    fn file_read(&self, position: u64, address: u32, length: u32) {
        self.read_initrd(position, address, length);
    }
}

impl Kernel {
    pub fn call_wasi<T>(
        &self,
        action: impl FnOnce(&Wasi, &mut KernelWasi<'_>) -> Result<T, WasiError>,
    ) -> Result<T, WasiError> {
        let Some(wasi) = self.wasi.borrow().clone() else {
            return Err(WasiError::ImportFailed);
        };
        let mut platform = WasiPlatform::new(&self.platform, self);
        action(&wasi, &mut platform)
    }

    pub fn wasi_status(
        &self,
        action: impl FnOnce(&Wasi, &mut KernelWasi<'_>) -> Result<(), WasiError>,
    ) -> u32 {
        status(self.call_wasi(action))
    }

    pub fn clock_time_get(&self, id: u32, time: u32) -> u32 {
        let monotonic = id != CLOCK_REALTIME && id <= CLOCK_THREAD_CPUTIME;
        if let (true, Some(poller)) = (monotonic, self.poller()) {
            poller.poll();
        }
        u32::from(clock_time_get(&mut GuestClock::of(&self.platform), id, time))
    }

    pub fn jit_capabilities(&self) -> i32 {
        self.jit.capabilities()
    }

    pub fn jit_compile(&self, pointer: u64, length: u64, slot: u32, flags: u32) -> i32 {
        self.jit.compile(pointer, length, slot, flags)
    }

    pub fn jit_free(&self, slot: u32) {
        self.jit.free(slot);
    }

    pub fn exit_from_kernel(&self, code: i32) -> i32 {
        self.wasi_exit(code);
        suspend_forever()
    }
}
