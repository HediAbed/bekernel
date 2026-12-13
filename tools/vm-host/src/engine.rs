use std::pin::pin;
use std::task::{Context, Poll, Waker};

use wasmtime::{Config, Engine, Module, OptLevel, Strategy};

const ASYNC_STACK_BYTES: usize = 512 * 1024;
const MAX_WASM_STACK_BYTES: usize = 384 * 1024;
const KERNEL_IMPORT_MODULE: &str = "bekernel";
const SMP_IMPORT: &str = "wasm_cpu_start";

pub fn new_engine() -> wasmtime::Result<Engine> {
    let mut config = Config::new();
    config.strategy(Strategy::Cranelift).cranelift_opt_level(OptLevel::None);
    config.wasm_threads(true).shared_memory(true).parallel_compilation(true);
    config.epoch_interruption(true);
    config.async_stack_size(ASYNC_STACK_BYTES).max_wasm_stack(MAX_WASM_STACK_BYTES);
    Engine::new(&config)
}

#[must_use]
pub fn imports_smp(module: &Module) -> bool {
    module.imports().any(|import| import.module() == KERNEL_IMPORT_MODULE && import.name() == SMP_IMPORT)
}

pub fn block_on<T>(future: impl Future<Output = T>) -> T {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return value;
        }
        std::thread::yield_now();
    }
}
