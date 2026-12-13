use device_kit::{GuestFault, Host, number::exact_u64};
use device_wasi::Platform;
use host_core::{CLOCK_REALTIME, ClockStore};

use crate::abi;
use crate::guest::BrowserHost;
use crate::platform::BrowserPlatform;

const NANOSECONDS_PER_MILLISECOND: u64 = 1_000_000;

pub trait WasiSinks {
    fn console_write(&self, address: u32, length: u32);
    fn stderr_write(&self, bytes: &[u8]);

    fn file_read(&self, _position: u64, _address: u32, _length: u32) {}
}

#[derive(Debug)]
pub struct WasiPlatform<'a, S: WasiSinks> {
    host: BrowserHost,
    sinks: &'a S,
    guest_bytes: u64,
    last_monotonic: Option<u64>,
    reusing_clock: bool,
}

impl<'a, S: WasiSinks> WasiPlatform<'a, S> {
    #[must_use]
    pub fn new(platform: &BrowserPlatform, sinks: &'a S) -> Self {
        Self {
            host: platform.bridged_host(),
            sinks,
            guest_bytes: platform.guest_size(),
            last_monotonic: None,
            reusing_clock: false,
        }
    }

    pub fn reuse_clock(&mut self) {
        self.reusing_clock = true;
    }
}

impl<S: WasiSinks> Host for WasiPlatform<'_, S> {
    fn write_guest(&mut self, address: u64, bytes: &[u8]) -> Result<(), GuestFault> {
        self.host.write_guest(address, bytes)
    }

    fn read_guest(&mut self, address: u64, target: &mut [u8]) -> Result<(), GuestFault> {
        self.host.read_guest(address, target)
    }

    fn raise(&mut self) {
        self.host.raise();
    }

    fn import_failed(&mut self) -> bool {
        self.host.import_failed()
    }
}

fn realtime_ns() -> u64 {
    let milliseconds = exact_u64(abi::now().floor()).unwrap_or_default();
    milliseconds.saturating_mul(NANOSECONDS_PER_MILLISECOND)
}

fn monotonic_ns() -> u64 {
    #[expect(clippy::cast_precision_loss)]
    let scale = NANOSECONDS_PER_MILLISECOND as f64;
    exact_u64((abi::monotonic() * scale).round()).unwrap_or_default()
}

impl<S: WasiSinks> Platform for WasiPlatform<'_, S> {
    fn clock_ns(&mut self, clock: u32) -> u64 {
        if clock == CLOCK_REALTIME {
            return realtime_ns();
        }
        match self.last_monotonic {
            Some(reading) if self.reusing_clock => reading,
            _ => *self.last_monotonic.insert(monotonic_ns()),
        }
    }

    fn guest_bytes(&mut self) -> u64 {
        self.guest_bytes
    }

    fn console_write(&mut self, address: u32, length: u32) {
        self.sinks.console_write(address, length);
    }

    fn stderr_write(&mut self, address: u32, length: u32) {
        let mut bytes = vec![0; usize::try_from(length).unwrap_or_default()];
        if self.host.read_guest(u64::from(address), &mut bytes).is_ok() {
            self.sinks.stderr_write(&bytes);
        }
    }

    fn stdin_queued(&mut self) -> u64 {
        0
    }

    fn stdin_read(&mut self, _address: u32, _length: u32) -> u32 {
        0
    }

    fn file_read(&mut self, _file: u32, position: u64, address: u32, length: u32) {
        self.sinks.file_read(position, address, length);
    }

    fn random_fill(&mut self, target: &mut [u8]) {
        abi::fill_random(target);
    }
}

#[derive(Debug)]
pub struct GuestClock {
    host: BrowserHost,
}

impl GuestClock {
    #[must_use]
    pub fn of(platform: &BrowserPlatform) -> Self {
        Self { host: platform.bridged_host() }
    }
}

impl ClockStore for GuestClock {
    fn store_clock(&mut self, clock: u32, address: u32) -> Result<(), GuestFault> {
        let nanoseconds = if clock == CLOCK_REALTIME { realtime_ns() } else { monotonic_ns() };
        self.host.write_guest(u64::from(address), &nanoseconds.to_le_bytes())
    }
}
