use wasmtime::{Caller, Linker, Result};

use super::with_machine;
use crate::scheduler::KERNEL_MODULE;
use crate::state::HostState;
use crate::unwind::Unwind;

fn input<T>(
    caller: &mut Caller<'_, HostState>,
    action: impl FnOnce(&mut crate::input_device::InputHostDevice) -> T,
) -> Result<T> {
    with_machine(caller, |machine| machine.input.as_mut().map(action))?.ok_or_else(|| {
        Unwind::Fatal("the kernel used an input import without an input device".to_owned()).into_error()
    })
}

pub fn define_input(linker: &mut Linker<HostState>) -> Result<()> {
    let module = KERNEL_MODULE;
    linker.func_wrap(module, "wasm_driver_input_init", |mut caller: Caller<'_, HostState>| {
        input(&mut caller, crate::input_device::InputHostDevice::init)
    })?;
    linker.func_wrap(
        module,
        "wasm_driver_input_read",
        |mut caller: Caller<'_, HostState>, buffer: i64, max: i64| {
            input(&mut caller, |device| device.read(buffer.cast_unsigned(), max))
        },
    )?;
    linker.func_wrap(module, "wasm_driver_input_state", |mut caller: Caller<'_, HostState>, mask: i32| {
        input(&mut caller, |device| device.set_open(mask.cast_unsigned()))
    })?;
    Ok(())
}
