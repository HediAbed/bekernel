use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use device_kit::{GuestFault, Host};
use device_wasi::{Errno, Platform, PollStart, Wasi, WasiError, encode_setup, random_get, status};
use host_core::{CLOCK_REALTIME, PlatformClock, clock_time_get};

use crate::link::DeviceLink;
use crate::streams::Streams;

pub const ERRNO_SUCCESS: i32 = Errno::Success as i32;
const KERNEL_PROGRAM_NAME: &str = "vmlinux";
const INITRD_FILE_NAME: &str = "initrd";
const MILLISECONDS_PER_SECOND: f64 = 1000.0;
const POLL_FOREVER: Duration = Duration::from_secs(60);
const POLL_ERROR: i32 = 29;
pub const POLL_ARGUMENTS: usize = 4;

#[derive(Debug, thiserror::Error)]
pub enum WasiSetupError {
    #[error("the WASI setup is not valid: {0}")]
    Malformed(String),
}

pub struct WasiPlatform {
    link: DeviceLink,
    initrd: Arc<[u8]>,
    started: Instant,
    streams: Streams,
}

impl std::fmt::Debug for WasiPlatform {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("WasiPlatform")
    }
}

impl WasiPlatform {
    #[must_use]
    pub fn standard_streams(link: DeviceLink, streams: Streams, started: Instant) -> Self {
        Self { link, initrd: Arc::from([]), started, streams }
    }
}

impl Host for WasiPlatform {
    fn write_guest(&mut self, address: u64, bytes: &[u8]) -> Result<(), GuestFault> {
        self.link.write_guest(address, bytes)
    }

    fn read_guest(&mut self, address: u64, target: &mut [u8]) -> Result<(), GuestFault> {
        self.link.read_guest(address, target)
    }

    fn raise(&mut self) {}

    fn import_failed(&mut self) -> bool {
        false
    }
}

fn monotonic_ns(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

fn realtime_ns() -> u64 {
    let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(since_epoch.as_nanos()).unwrap_or(u64::MAX)
}

impl Platform for WasiPlatform {
    fn clock_ns(&mut self, clock: u32) -> u64 {
        clock_ns(clock, self.started)
    }

    fn guest_bytes(&mut self) -> u64 {
        self.link.guest().len() as u64
    }

    fn console_write(&mut self, address: u32, length: u32) {
        let console = &self.streams.console;
        let _ = self.link.guest().read_chunks(u64::from(address), length as usize, |bytes| {
            console.write(bytes);
            Ok::<(), std::convert::Infallible>(())
        });
    }

    fn stderr_write(&mut self, address: u32, length: u32) {
        let stderr = &self.streams.stderr;
        let _ = self.link.guest().read_chunks(u64::from(address), length as usize, |bytes| {
            stderr.push(bytes);
            Ok::<(), std::convert::Infallible>(())
        });
    }

    fn stdin_queued(&mut self) -> u64 {
        0
    }

    fn stdin_read(&mut self, _address: u32, _length: u32) -> u32 {
        0
    }

    fn file_read(&mut self, _file: u32, position: u64, address: u32, length: u32) {
        let start = usize::try_from(position).unwrap_or(usize::MAX).min(self.initrd.len());
        let end = start.saturating_add(length as usize).min(self.initrd.len());
        let _ = self.link.guest().write(u64::from(address), &self.initrd[start..end]);
    }

    fn random_fill(&mut self, target: &mut [u8]) {
        let _ = crate::entropy::fill(target);
    }
}

pub fn clock_ns(clock: u32, epoch: Instant) -> u64 {
    if clock == CLOCK_REALTIME { realtime_ns() } else { monotonic_ns(epoch) }
}

#[derive(Debug)]
pub struct WasiDevice {
    wasi: Wasi,
    platform: WasiPlatform,
}

impl WasiDevice {
    pub fn new(
        link: DeviceLink,
        cmdline: &str,
        initrd: Arc<[u8]>,
        streams: Streams,
        started: Instant,
    ) -> Result<Self, WasiSetupError> {
        let setup = encode_setup(&[KERNEL_PROGRAM_NAME, cmdline], &[(INITRD_FILE_NAME, initrd.len() as u64)]);
        let wasi = Wasi::from_setup(&setup).map_err(|error| WasiSetupError::Malformed(error.to_string()))?;
        Ok(Self { wasi, platform: WasiPlatform { link, initrd, started, streams } })
    }

    pub fn call(&mut self, action: impl FnOnce(&Wasi, &mut WasiPlatform) -> Result<(), WasiError>) -> i32 {
        i32::try_from(status(action(&self.wasi, &mut self.platform))).unwrap_or(POLL_ERROR)
    }

    pub fn clock_time_get(&mut self, id: u32, time: u32) -> i32 {
        i32::from(clock_time_get(&mut PlatformClock(&mut self.platform), id, time) as u16)
    }

    pub fn random_get(&mut self, buffer: u32, length: u32) -> i32 {
        self.call(|_, platform| random_get(platform, buffer, length))
    }

    pub fn poll_begin(&mut self, arguments: [u32; POLL_ARGUMENTS]) -> PollOutcome {
        let [subscriptions, events, count, count_at] = arguments;
        match self.wasi.poll_begin(&mut self.platform, subscriptions, events, count, count_at) {
            Ok(PollStart::Answered) => PollOutcome::Answered(ERRNO_SUCCESS),
            Ok(PollStart::Waiting) => {
                let wait_ms = self.wasi.poll_wait_ms(&mut self.platform).unwrap_or(f64::INFINITY);
                PollOutcome::Waiting(if wait_ms.is_finite() {
                    Duration::from_secs_f64(wait_ms.max(0.0) / MILLISECONDS_PER_SECOND)
                } else {
                    POLL_FOREVER
                })
            }
            Err(_) => PollOutcome::Answered(POLL_ERROR),
        }
    }

    pub fn poll_complete(&mut self) -> i32 {
        self.call(Wasi::poll_complete)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PollOutcome {
    Answered(i32),
    Waiting(Duration),
}
