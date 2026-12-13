use wasmtime::{Caller, Linker, Result};

use super::with_machine;
use crate::state::HostState;
use crate::unwind::Unwind;
use crate::wasi_device::{ERRNO_SUCCESS, PollOutcome};

pub const WASI_MODULE: &str = "wasi_snapshot_preview1";

fn address(value: i32) -> u32 {
    value.cast_unsigned()
}

fn define_args_and_random(linker: &mut Linker<HostState>) -> Result<()> {
    linker.func_wrap(
        WASI_MODULE,
        "args_sizes_get",
        |mut caller: Caller<'_, HostState>, count_at: i32, size_at: i32| {
            with_machine(&mut caller, |machine| {
                machine
                    .wasi
                    .call(|wasi, platform| wasi.args_sizes_get(platform, address(count_at), address(size_at)))
            })
        },
    )?;
    linker.func_wrap(
        WASI_MODULE,
        "args_get",
        |mut caller: Caller<'_, HostState>, table: i32, block: i32| {
            with_machine(&mut caller, |machine| {
                machine.wasi.call(|wasi, platform| wasi.args_get(platform, address(table), address(block)))
            })
        },
    )?;
    linker.func_wrap(
        WASI_MODULE,
        "random_get",
        |mut caller: Caller<'_, HostState>, buffer: i32, length: i32| {
            with_machine(&mut caller, |machine| machine.wasi.random_get(address(buffer), address(length)))
        },
    )?;
    Ok(())
}

fn define_descriptors(linker: &mut Linker<HostState>) -> Result<()> {
    linker.func_wrap(
        WASI_MODULE,
        "fd_write",
        |mut caller: Caller<'_, HostState>, fd: i32, table: i32, count: i32, written: i32| {
            with_machine(&mut caller, |machine| {
                machine.wasi.call(|wasi, platform| {
                    wasi.fd_write(platform, address(fd), address(table), address(count), address(written))
                })
            })
        },
    )?;
    linker.func_wrap(
        WASI_MODULE,
        "fd_read",
        |mut caller: Caller<'_, HostState>, fd: i32, table: i32, count: i32, read: i32| {
            with_machine(&mut caller, |machine| {
                machine.wasi.call(|wasi, platform| {
                    wasi.fd_read(platform, address(fd), address(table), address(count), address(read))
                })
            })
        },
    )?;
    linker.func_wrap(WASI_MODULE, "fd_close", |mut caller: Caller<'_, HostState>, fd: i32| {
        with_machine(&mut caller, |machine| machine.wasi.call(|wasi, _| wasi.fd_close(address(fd))))
    })?;
    linker.func_wrap(
        WASI_MODULE,
        "fd_filestat_get",
        |mut caller: Caller<'_, HostState>, fd: i32, at: i32| {
            with_machine(&mut caller, |machine| {
                machine.wasi.call(|wasi, platform| wasi.fd_filestat_get(platform, address(fd), address(at)))
            })
        },
    )?;
    linker.func_wrap(
        WASI_MODULE,
        "fd_prestat_get",
        |mut caller: Caller<'_, HostState>, fd: i32, at: i32| {
            with_machine(&mut caller, |machine| {
                machine.wasi.call(|wasi, platform| wasi.fd_prestat_get(platform, address(fd), address(at)))
            })
        },
    )?;
    Ok(())
}

fn define_path_open(linker: &mut Linker<HostState>) -> Result<()> {
    linker.func_wrap(
        WASI_MODULE,
        "path_open",
        |mut caller: Caller<'_, HostState>,
         directory: i32,
         _directory_flags: i32,
         path: i32,
         path_length: i32,
         open_flags: i32,
         _rights_base: i64,
         _rights_inheriting: i64,
         _descriptor_flags: i32,
         opened_at: i32| {
            with_machine(&mut caller, |machine| {
                machine.wasi.call(|wasi, platform| {
                    wasi.path_open(
                        platform,
                        address(directory),
                        address(path),
                        address(path_length),
                        address(open_flags),
                        address(opened_at),
                    )
                })
            })
        },
    )?;
    Ok(())
}

fn define_time_and_control(linker: &mut Linker<HostState>) -> Result<()> {
    linker.func_wrap(
        WASI_MODULE,
        "clock_time_get",
        |mut caller: Caller<'_, HostState>, id: i32, _precision: i64, time: i32| {
            with_machine(&mut caller, |machine| {
                let pumped =
                    if machine.interrupts.attention_pending() { machine.pump().map(drop) } else { Ok(()) };
                pumped.map(|()| machine.wasi.clock_time_get(address(id), address(time)))
            })?
            .map_err(Unwind::into_error)
        },
    )?;
    linker.func_wrap(
        WASI_MODULE,
        "poll_oneoff",
        |mut caller: Caller<'_, HostState>, subscriptions: i32, events: i32, count: i32, count_at: i32| {
            let arguments = [address(subscriptions), address(events), address(count), address(count_at)];
            with_machine(&mut caller, |machine| match machine.wasi.poll_begin(arguments) {
                PollOutcome::Answered(status) => Ok(status),
                PollOutcome::Waiting(wait) => {
                    machine.wait_for_work(wait).map(|()| machine.wasi.poll_complete())
                }
            })?
            .map_err(Unwind::into_error)
        },
    )?;
    linker.func_wrap(WASI_MODULE, "sched_yield", |mut caller: Caller<'_, HostState>| {
        with_machine(&mut caller, |machine| machine.pump().map(|_| ERRNO_SUCCESS))?
            .map_err(Unwind::into_error)
    })?;
    linker.func_wrap(WASI_MODULE, "proc_exit", |_: Caller<'_, HostState>, code: i32| -> Result<()> {
        Err(Unwind::Exit(code).into_error())
    })?;
    Ok(())
}

pub fn define_wasi(linker: &mut Linker<HostState>) -> Result<()> {
    define_args_and_random(linker)?;
    define_descriptors(linker)?;
    define_path_open(linker)?;
    define_time_and_control(linker)
}
