use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use wasmtime::{Engine, Store, StoreHookState, UpdateDeadline};

use crate::health::Health;
use crate::state::HostState;

const EPOCH_TICK: Duration = Duration::from_millis(100);
const EPOCHS_BETWEEN_CHECKS: u64 = 1;

fn check(mut context: StoreHookState<'_, HostState>) -> wasmtime::Result<UpdateDeadline> {
    context.data_mut().watch().map_err(crate::unwind::Unwind::into_error)?;
    Ok(UpdateDeadline::Continue(EPOCHS_BETWEEN_CHECKS))
}

pub fn disarm(store: &mut Store<HostState>) {
    store.set_epoch_deadline(u64::MAX);
}

pub fn arm(store: &mut Store<HostState>) {
    store.set_epoch_deadline(EPOCHS_BETWEEN_CHECKS);
    store.epoch_deadline_callback(check);
}

pub fn start_ticker(engine: Engine, health: Arc<Health>) -> JoinHandle<()> {
    thread::spawn(move || {
        while !health.is_stopping() {
            thread::sleep(EPOCH_TICK);
            engine.increment_epoch();
        }
        engine.increment_epoch();
    })
}

#[cfg(test)]
mod tests {
    use wasmtime::{Linker, Module};

    use super::*;
    use crate::engine::{block_on, new_engine};
    use crate::log::Logger;
    use crate::state::CpuParts;
    use crate::unwind::Unwind;

    const SPIN: &str = r#"(module (func (export "spin") (loop (br 0))))"#;

    #[test]
    fn a_guest_spinning_in_wasm_is_interrupted_once_the_machine_is_stopping() {
        let engine = new_engine().unwrap();
        let module = Module::new(&engine, wat::parse_str(SPIN).unwrap()).unwrap();
        let health = Arc::new(Health::default());
        let mut parts = CpuParts::detached(Logger::new(|_| {}), health.clone());
        parts.cpu = 1;
        let mut store = Store::new(&engine, HostState::new(parts, None));
        arm(&mut store);
        let instance = block_on(Linker::new(&engine).instantiate_async(&mut store, &module)).unwrap();
        let spin = instance.get_typed_func::<(), ()>(&mut store, "spin").unwrap();
        let ticker = start_ticker(engine, health.clone());
        let stopper = health.clone();
        let stop = thread::spawn(move || {
            thread::sleep(EPOCH_TICK * 3);
            stopper.stop();
        });
        let error = block_on(spin.call_async(&mut store, ())).unwrap_err();
        assert!(matches!(error.downcast::<Unwind>(), Ok(Unwind::Stopped(_))));
        stop.join().unwrap();
        ticker.join().unwrap();
    }
}
