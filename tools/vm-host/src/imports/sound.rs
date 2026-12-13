use wasmtime::{Caller, Linker, Result};

use super::with_machine;
use crate::scheduler::KERNEL_MODULE;
use crate::sound::SoundHostDevice;
use crate::state::HostState;
use crate::unwind::Unwind;

fn sound<T>(caller: &mut Caller<'_, HostState>, action: impl FnOnce(&mut SoundHostDevice) -> T) -> Result<T> {
    with_machine(caller, |machine| machine.sound.as_mut().map(action))?.ok_or_else(|| {
        Unwind::Fatal("the kernel used a sound import without a sound device".to_owned()).into_error()
    })
}

pub fn define_sound(linker: &mut Linker<HostState>) -> Result<()> {
    let module = KERNEL_MODULE;
    linker.func_wrap(module, "wasm_driver_sound_init", |mut caller: Caller<'_, HostState>| {
        sound(&mut caller, |device| device.init())
    })?;
    linker.func_wrap(
        module,
        "wasm_driver_sound_event",
        |mut caller: Caller<'_, HostState>, code: i32, rate: i32, channels: i32, format: i32| {
            sound(&mut caller, |device| {
                device.event(
                    code.cast_unsigned(),
                    rate.cast_unsigned(),
                    channels.cast_unsigned(),
                    format.cast_unsigned(),
                );
            })
        },
    )?;
    linker.func_wrap(
        module,
        "wasm_driver_sound_write",
        |mut caller: Caller<'_, HostState>, address: i64, bytes: i64| {
            sound(&mut caller, |device| device.write(address.cast_unsigned(), bytes.cast_unsigned()))
        },
    )?;
    Ok(())
}
