use std::sync::atomic::Ordering;

use device_kit::GuestFault;
use device_wasi::{Wasi, WasiError, random_get, status};
use host_core::{ClockStore, clock_time_get as shared_clock_time_get};
use wasmtime::{Caller, Linker, Result};

use super::wasi::WASI_MODULE;
use super::{NOT_SUPPORTED, define_stacktrace};
use crate::link::DeviceLink;
use crate::scheduler::KERNEL_MODULE;
use crate::smp::start_cpu;
use crate::state::HostState;
use crate::unwind::Unwind;
use crate::wasi_device::{ERRNO_SUCCESS, WasiPlatform, clock_ns};

thread_local! {
    static STANDARD_STREAMS: Wasi = Wasi::default();
}

struct GuestClock<'a>(&'a HostState);

impl ClockStore for GuestClock<'_> {
    fn store_clock(&mut self, clock: u32, address: u32) -> Result<(), GuestFault> {
        let nanoseconds = clock_ns(clock, self.0.epoch);
        self.0
            .guest
            .write(u64::from(address), &nanoseconds.to_le_bytes())
            .map_err(|_| GuestFault { address: u64::from(address), length: size_of::<u64>() })
    }
}

fn clock_time_get(caller: &Caller<'_, HostState>, id: u32, time: u32) -> i32 {
    i32::from(shared_clock_time_get(&mut GuestClock(caller.data()), id, time) as u16)
}

fn with_streams(
    caller: &Caller<'_, HostState>,
    action: impl FnOnce(&Wasi, &mut WasiPlatform) -> std::result::Result<(), WasiError>,
) -> i32 {
    let state = caller.data();
    let Some(pool) = state.pool.as_ref() else { return ERRNO_SUCCESS };
    let link = DeviceLink::new(state.guest.clone(), pool.interrupts.clone(), None);
    let mut platform = WasiPlatform::standard_streams(link, pool.streams.clone(), state.epoch);
    let code = STANDARD_STREAMS.with(|wasi| status(action(wasi, &mut platform)));
    i32::try_from(code).unwrap_or(i32::MAX)
}

fn define_cpu_facts(linker: &mut Linker<HostState>) -> Result<()> {
    linker.func_wrap(KERNEL_MODULE, "wasm_init_flag", |caller: Caller<'_, HostState>| -> i64 {
        caller.data().pool.as_ref().map_or(0, |pool| pool.init_flag.load(Ordering::Acquire).cast_signed())
    })?;
    linker.func_wrap(KERNEL_MODULE, "wasm_cpu_count", |caller: Caller<'_, HostState>| {
        caller.data().cpus.cast_signed()
    })?;
    Ok(())
}

pub fn define_cpu_start(linker: &mut Linker<HostState>) -> Result<()> {
    define_cpu_facts(linker)?;
    linker.func_wrap(
        KERNEL_MODULE,
        "wasm_cpu_start",
        |caller: Caller<'_, HostState>, cpu: i32, idle: i64| match &caller.data().pool {
            Some(pool) => start_cpu(pool, cpu.cast_unsigned(), idle),
            None => NOT_SUPPORTED,
        },
    )?;
    Ok(())
}

pub fn define_secondary(linker: &mut Linker<HostState>) -> Result<()> {
    define_cpu_facts(linker)?;
    linker.func_wrap(
        KERNEL_MODULE,
        "wasm_cpu_start",
        |_: Caller<'_, HostState>, _cpu: i32, _idle: i64| NOT_SUPPORTED,
    )?;
    define_stacktrace(linker)?;
    linker.func_wrap(
        WASI_MODULE,
        "clock_time_get",
        |caller: Caller<'_, HostState>, id: i32, _precision: i64, time: i32| {
            caller.data().alive().map_err(Unwind::into_error)?;
            Ok(clock_time_get(&caller, id.cast_unsigned(), time.cast_unsigned()))
        },
    )?;
    linker.func_wrap(
        WASI_MODULE,
        "random_get",
        |caller: Caller<'_, HostState>, buffer: i32, length: i32| {
            with_streams(&caller, |_, platform| {
                random_get(platform, buffer.cast_unsigned(), length.cast_unsigned())
            })
        },
    )?;
    linker.func_wrap(
        WASI_MODULE,
        "fd_write",
        |caller: Caller<'_, HostState>, fd: i32, iovecs: i32, count: i32, written: i32| {
            with_streams(&caller, |wasi, platform| {
                wasi.fd_write(
                    platform,
                    fd.cast_unsigned(),
                    iovecs.cast_unsigned(),
                    count.cast_unsigned(),
                    written.cast_unsigned(),
                )
            })
        },
    )?;
    linker.func_wrap(WASI_MODULE, "sched_yield", |caller: Caller<'_, HostState>| {
        caller.data().alive().map_err(Unwind::into_error)?;
        std::thread::yield_now();
        Ok(ERRNO_SUCCESS)
    })?;
    linker.func_wrap(WASI_MODULE, "proc_exit", |_: Caller<'_, HostState>, code: i32| -> Result<()> {
        Err(Unwind::Exit(code).into_error())
    })?;
    Ok(())
}
