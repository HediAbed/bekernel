use wasmtime::{Caller, Linker, Result};

use super::with_machine;
use crate::scheduler::KERNEL_MODULE;
use crate::state::HostState;
use crate::unwind::Unwind;
use crate::virtio::VirtioBus;

fn bus<T>(caller: &mut Caller<'_, HostState>, action: impl FnOnce(&mut VirtioBus) -> T) -> Result<T> {
    with_machine(caller, |machine| machine.virtio.as_mut().map(action))?.ok_or_else(|| {
        Unwind::Fatal("the kernel used a virtio import without a virtio bus".to_owned()).into_error()
    })
}

fn define_negotiation(linker: &mut Linker<HostState>) -> Result<()> {
    let module = KERNEL_MODULE;
    linker.func_wrap(
        module,
        "wasm_driver_virtio_init",
        |mut caller: Caller<'_, HostState>, index: i32| bus(&mut caller, |bus| bus.init(index)),
    )?;
    linker.func_wrap(
        module,
        "wasm_driver_virtio_features",
        |mut caller: Caller<'_, HostState>, device: i32| bus(&mut caller, |bus| bus.features(device)),
    )?;
    linker.func_wrap(
        module,
        "wasm_driver_virtio_set_features",
        |mut caller: Caller<'_, HostState>, device: i32, features: i64| {
            bus(&mut caller, |bus| bus.set_features(device, features))
        },
    )?;
    linker.func_wrap(
        module,
        "wasm_driver_virtio_config",
        |mut caller: Caller<'_, HostState>,
         device: i32,
         offset: i32,
         buffer: i64,
         length: i32,
         write: i32| { bus(&mut caller, |bus| bus.config(device, offset, buffer, length, write)) },
    )?;
    linker.func_wrap(
        module,
        "wasm_driver_virtio_status",
        |mut caller: Caller<'_, HostState>, device: i32, status: i32| {
            bus(&mut caller, |bus| bus.status(device, status))
        },
    )?;
    Ok(())
}

fn define_queues(linker: &mut Linker<HostState>) -> Result<()> {
    let module = KERNEL_MODULE;
    linker.func_wrap(
        module,
        "wasm_driver_virtio_queue_max",
        |mut caller: Caller<'_, HostState>, device: i32, index: i32| {
            bus(&mut caller, |bus| bus.queue_max(device, index))
        },
    )?;
    linker.func_wrap(
        module,
        "wasm_driver_virtio_queue_set",
        |mut caller: Caller<'_, HostState>,
         device: i32,
         index: i32,
         num: i32,
         desc: i64,
         avail: i64,
         used: i64| { bus(&mut caller, |bus| bus.queue_set(device, index, num, desc, avail, used)) },
    )?;
    linker.func_wrap(
        module,
        "wasm_driver_virtio_notify",
        |mut caller: Caller<'_, HostState>, device: i32, index: i32| {
            bus(&mut caller, |bus| bus.notify(device, index))
        },
    )?;
    linker.func_wrap(
        module,
        "wasm_driver_virtio_interrupt",
        |mut caller: Caller<'_, HostState>, device: i32| bus(&mut caller, |bus| bus.interrupt(device)),
    )?;
    Ok(())
}

pub fn define_virtio(linker: &mut Linker<HostState>) -> Result<()> {
    define_negotiation(linker)?;
    define_queues(linker)
}
