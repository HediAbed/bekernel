mod absent;
mod devices;
mod input;
mod net;
mod secondary;
mod sound;
mod virtio;
mod wasi;

use wasmtime::{Caller, Result};

use crate::machine::Machine;
use crate::state::HostState;

pub use absent::{
    define_input_absent, define_kernel_basics, define_network_absent, define_sound_absent, define_stacktrace,
    define_virtio_absent,
};
pub use devices::define_devices;
pub use host_core::NOT_SUPPORTED;
pub use input::define_input;
pub use net::define_net;
pub use secondary::{define_cpu_start, define_secondary};
pub use sound::define_sound;
pub use virtio::define_virtio;
pub use wasi::define_wasi;

pub(crate) fn with_machine<T>(
    caller: &mut Caller<'_, HostState>,
    action: impl FnOnce(&mut Machine) -> T,
) -> Result<T> {
    match caller.data_mut().machine() {
        Ok(machine) => Ok(action(machine)),
        Err(unwind) => Err(unwind.into_error()),
    }
}
