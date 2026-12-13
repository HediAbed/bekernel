use wasmtime::{Caller, Linker, Result};

use super::with_machine;
use crate::scheduler::KERNEL_MODULE;
use crate::state::HostState;

pub fn define_devices(linker: &mut Linker<HostState>) -> Result<()> {
    linker.func_wrap(
        KERNEL_MODULE,
        "wasm_driver_block_info",
        |mut caller: Caller<'_, HostState>, device: i32, info: i64| {
            with_machine(&mut caller, |machine| {
                machine.block.info(device.cast_unsigned(), info.cast_unsigned())
            })
        },
    )?;
    linker.func_wrap(
        KERNEL_MODULE,
        "wasm_driver_block_submit",
        |mut caller: Caller<'_, HostState>, request: i64| {
            with_machine(&mut caller, |machine| machine.block.submit(request.cast_unsigned()))
        },
    )?;
    linker.func_wrap(KERNEL_MODULE, "wasm_driver_block_reap", |mut caller: Caller<'_, HostState>| {
        with_machine(&mut caller, |machine| machine.block.reap().cast_signed())
    })?;
    linker.func_wrap(
        KERNEL_MODULE,
        "wasm_driver_vsock_init",
        |mut caller: Caller<'_, HostState>, cid: i32, rx_max: i32| {
            with_machine(&mut caller, |machine| {
                machine.vsock.init(cid.cast_unsigned(), rx_max.cast_unsigned())
            })
        },
    )?;
    linker.func_wrap(
        KERNEL_MODULE,
        "wasm_driver_vsock_send",
        |mut caller: Caller<'_, HostState>, header: i64, payload: i64, length: i32| {
            with_machine(&mut caller, |machine| {
                machine.vsock.send(header.cast_unsigned(), payload.cast_unsigned(), length.cast_unsigned())
            })
        },
    )?;
    linker.func_wrap(KERNEL_MODULE, "wasm_driver_vsock_rx_len", |mut caller: Caller<'_, HostState>| {
        with_machine(&mut caller, |machine| machine.vsock.rx_len())
    })?;
    linker.func_wrap(
        KERNEL_MODULE,
        "wasm_driver_vsock_recv",
        |mut caller: Caller<'_, HostState>, buffer: i64, max: i32| {
            with_machine(&mut caller, |machine| {
                machine.vsock.recv(buffer.cast_unsigned(), max.cast_unsigned())
            })
        },
    )?;
    linker.func_wrap(
        KERNEL_MODULE,
        "wasm_driver_vsock_keep",
        |_: Caller<'_, HostState>, _a: i32, _b: i32| crate::vsock_device::VsockHostDevice::keep(),
    )?;
    Ok(())
}
