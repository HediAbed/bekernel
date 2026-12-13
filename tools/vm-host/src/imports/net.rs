use wasmtime::{Caller, Linker, Result};

use super::with_machine;
use crate::scheduler::KERNEL_MODULE;
use crate::state::HostState;
use crate::unwind::Unwind;

fn net<T>(
    caller: &mut Caller<'_, HostState>,
    action: impl FnOnce(&mut crate::net::NetHostDevice) -> T,
) -> Result<T> {
    with_machine(caller, |machine| machine.net.as_mut().map(action))?.ok_or_else(|| {
        Unwind::Fatal("the kernel used a network import without a network device".to_owned()).into_error()
    })
}

pub fn define_net(linker: &mut Linker<HostState>) -> Result<()> {
    let module = KERNEL_MODULE;
    linker.func_wrap(module, "wasm_driver_net_init", |mut caller: Caller<'_, HostState>, address: i64| {
        net(&mut caller, |device| device.init(address.cast_unsigned()))
    })?;
    linker.func_wrap(
        module,
        "wasm_driver_net_send",
        |mut caller: Caller<'_, HostState>, address: i64, length: i64| {
            net(&mut caller, |device| device.send(address.cast_unsigned(), length))
        },
    )?;
    linker.func_wrap(module, "wasm_driver_net_rx_len", |mut caller: Caller<'_, HostState>| {
        net(&mut caller, |device| device.rx_len())
    })?;
    linker.func_wrap(
        module,
        "wasm_driver_net_recv",
        |mut caller: Caller<'_, HostState>, address: i64, max: i64| {
            net(&mut caller, |device| device.recv(address.cast_unsigned(), max))
        },
    )?;
    Ok(())
}
