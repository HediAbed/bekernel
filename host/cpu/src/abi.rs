#![allow(unsafe_code)]

use host_browser::abi::{Linking, attach_linking, error_message_of, read_cpu_init, set_clock_offset};
use host_browser::js::OWN_MEMORY;
use host_browser::{Handle, attach, report_panics, suspend_forever};
use host_core::NOT_SUPPORTED;

use crate::boot::start;
use crate::cpu::{Boot, Cpu, with_cpu};

#[unsafe(no_mangle)]
pub extern "C" fn host_attach() {
    attach();
    report_panics();
    attach_linking(Linking {
        switch_to: Some(wasm_switch_to),
        sched_yield: Some(sched_yield),
        proc_exit: Some(proc_exit),
        unsupported: Some(unsupported_call),
        ..Linking::default()
    });
    with_cpu(|cpu| cpu.platform.attach_own(OWN_MEMORY));
}

extern "C" fn unsupported_call(name: u32) -> i32 {
    with_cpu(|cpu| cpu.unsupported(Handle::new(name)));
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn host_start() {
    match read_cpu_init() {
        Ok(init) => {
            set_clock_offset(init.clock_offset);
            let boot = Boot {
                module: init.module,
                memory: init.memory,
                console: init.console,
                cpu: init.cpu,
                cpus: init.cpus,
                init_flag: init.init_flag,
                irq_word: init.irq_word,
            };
            start(boot, init.idle);
        }
        Err(error) => with_cpu(|cpu| cpu.fatal(&error_message_of(error))),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_stack_drop(task: i64) {
    host_browser::drop_task(task);
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_switch_to(previous: i64, next: i64, is_new: i32, previous_dead: i32) -> i32 {
    host_browser::switch_to_suspending(previous, next, is_new != 0, previous_dead != 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn sched_yield() -> i32 {
    host_browser::yield_suspending()
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_init_flag() -> u64 {
    u64::from(with_cpu(Cpu::init_flag))
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_cpu_count() -> u32 {
    with_cpu(Cpu::cpu_count)
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_cpu_start(_cpu: u32, _idle: u64) -> i32 {
    NOT_SUPPORTED
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_dump_stacktrace(buffer: u64, max: u64) {
    with_cpu(|cpu| cpu.dump_stack(buffer, max));
}

#[unsafe(no_mangle)]
pub extern "C" fn kw_host_jit_caps() -> i32 {
    with_cpu(|cpu| cpu.jit.capabilities())
}

#[unsafe(no_mangle)]
pub extern "C" fn kw_host_jit_compile(pointer: u64, length: u64, slot: u32, flags: u32) -> i32 {
    with_cpu(|cpu| cpu.jit.compile(pointer, length, slot, flags))
}

#[unsafe(no_mangle)]
pub extern "C" fn kw_host_jit_free(slot: u32) {
    with_cpu(|cpu| cpu.jit.free(slot));
}

#[unsafe(no_mangle)]
pub extern "C" fn clock_time_get(id: u32, _precision: u64, time: u32) -> u32 {
    with_cpu(|cpu| cpu.clock_time_get(id, time))
}

#[unsafe(export_name = "random_get")]
pub extern "C" fn random_get_call(buffer: u32, length: u32) -> u32 {
    with_cpu(|cpu| cpu.wasi_status(|_, host| device_wasi::random_get(host, buffer, length)))
}

#[unsafe(no_mangle)]
pub extern "C" fn fd_write(descriptor: u32, table: u32, count: u32, written_at: u32) -> u32 {
    with_cpu(|cpu| cpu.wasi_status(|wasi, host| wasi.fd_write(host, descriptor, table, count, written_at)))
}

#[unsafe(no_mangle)]
pub extern "C" fn proc_exit(code: i32) -> i32 {
    with_cpu(|cpu| cpu.exit(code));
    suspend_forever()
}
