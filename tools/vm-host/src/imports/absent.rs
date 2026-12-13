use device_kit::errno;
use wasmtime::{Caller, Linker, Result};

use crate::scheduler::KERNEL_MODULE;
use crate::state::HostState;

const NO_DEVICE: i32 = -19;
const NO_DEVICE_WIDE: i64 = -errno::ENODEV;
const BUSY: i32 = -16;
const NO_NETWORK: i64 = -1;
const NOTHING: i64 = 0;
const NO_CONSOLE_SIZE: i32 = 0;
const NO_QUEUE: i32 = 0;
const NO_DEVICE_ID: i32 = 0;
const NO_FEATURES: i64 = 0;
const NO_INTERRUPT: i32 = 0;
const EMPTY_TEXT: u8 = 0;

pub fn define_virtio_absent(linker: &mut Linker<HostState>) -> Result<()> {
    let module = KERNEL_MODULE;
    linker
        .func_wrap(module, "wasm_driver_virtio_init", |_: Caller<'_, HostState>, _index: i32| NO_DEVICE_ID)?;
    linker.func_wrap(module, "wasm_driver_virtio_features", |_: Caller<'_, HostState>, _device: i32| {
        NO_FEATURES
    })?;
    linker.func_wrap(
        module,
        "wasm_driver_virtio_set_features",
        |_: Caller<'_, HostState>, _device: i32, _features: i64| NO_DEVICE,
    )?;
    linker.func_wrap(
        module,
        "wasm_driver_virtio_config",
        |_: Caller<'_, HostState>, _device: i32, _offset: i32, _buffer: i64, _length: i32, _write: i32| {},
    )?;
    linker.func_wrap(
        module,
        "wasm_driver_virtio_status",
        |_: Caller<'_, HostState>, _device: i32, _status: i32| {},
    )?;
    linker.func_wrap(
        module,
        "wasm_driver_virtio_queue_max",
        |_: Caller<'_, HostState>, _device: i32, _index: i32| NO_QUEUE,
    )?;
    linker.func_wrap(
        module,
        "wasm_driver_virtio_queue_set",
        |_: Caller<'_, HostState>,
         _device: i32,
         _index: i32,
         _num: i32,
         _desc: i64,
         _avail: i64,
         _used: i64| NO_DEVICE,
    )?;
    linker.func_wrap(
        module,
        "wasm_driver_virtio_notify",
        |_: Caller<'_, HostState>, _device: i32, _index: i32| {},
    )?;
    linker.func_wrap(module, "wasm_driver_virtio_interrupt", |_: Caller<'_, HostState>, _device: i32| {
        NO_INTERRUPT
    })?;
    Ok(())
}

pub fn define_network_absent(linker: &mut Linker<HostState>) -> Result<()> {
    let module = KERNEL_MODULE;
    linker.func_wrap(module, "wasm_driver_net_init", |_: Caller<'_, HostState>, _address: i64| NO_NETWORK)?;
    linker.func_wrap(module, "wasm_driver_net_rx_len", |_: Caller<'_, HostState>| NOTHING)?;
    linker.func_wrap(
        module,
        "wasm_driver_net_recv",
        |_: Caller<'_, HostState>, _buffer: i64, _max: i64| NOTHING,
    )?;
    linker.func_wrap(
        module,
        "wasm_driver_net_send",
        |_: Caller<'_, HostState>, _buffer: i64, length: i64| length,
    )?;
    Ok(())
}

pub fn define_input_absent(linker: &mut Linker<HostState>) -> Result<()> {
    let module = KERNEL_MODULE;
    linker.func_wrap(module, "wasm_driver_input_init", |_: Caller<'_, HostState>| NO_DEVICE_WIDE)?;
    linker.func_wrap(
        module,
        "wasm_driver_input_read",
        |_: Caller<'_, HostState>, _buffer: i64, _max: i64| NOTHING,
    )?;
    linker.func_wrap(module, "wasm_driver_input_state", |_: Caller<'_, HostState>, _mask: i32| {})?;
    Ok(())
}

pub fn define_sound_absent(linker: &mut Linker<HostState>) -> Result<()> {
    let module = KERNEL_MODULE;
    linker.func_wrap(module, "wasm_driver_sound_init", |_: Caller<'_, HostState>| NO_DEVICE_WIDE)?;
    linker.func_wrap(
        module,
        "wasm_driver_sound_event",
        |_: Caller<'_, HostState>, _code: i32, _rate: i32, _channels: i32, _format: i32| {},
    )?;
    linker.func_wrap(
        module,
        "wasm_driver_sound_write",
        |_: Caller<'_, HostState>, _address: i64, _bytes: i64| NOTHING,
    )?;
    Ok(())
}

pub fn define_kernel_basics(linker: &mut Linker<HostState>) -> Result<()> {
    let module = KERNEL_MODULE;
    linker.func_wrap(module, "wasm_driver_console_size", |_: Caller<'_, HostState>| NO_CONSOLE_SIZE)?;
    linker.func_wrap(
        module,
        "wasm_snapshot_point",
        |_: Caller<'_, HostState>, _a: i32, _b: i64, _c: i64, _d: i64| BUSY,
    )?;
    define_stacktrace(linker)?;
    Ok(())
}

pub fn define_stacktrace(linker: &mut Linker<HostState>) -> Result<()> {
    linker.func_wrap(
        KERNEL_MODULE,
        "wasm_dump_stacktrace",
        |caller: Caller<'_, HostState>, buffer: i64, _max: i64| {
            let _ = caller.data().guest.write(buffer.cast_unsigned(), &[EMPTY_TEXT]);
        },
    )?;
    Ok(())
}
