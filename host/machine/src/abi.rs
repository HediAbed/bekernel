#![allow(unsafe_code)]

use std::cell::RefCell;

#[cfg(feature = "entry")]
use host_browser::abi::{Linking, attach_linking};
#[cfg(feature = "entry")]
use host_browser::js::OWN_MEMORY;
#[cfg(feature = "entry")]
use host_browser::{attach, report_panics};
use host_core::FORGOTTEN;

use crate::kernel::{Kernel, with_kernel};
use crate::machine::Machine;

const ENOSYS_SNAPSHOT: i32 = -16;
const NO_CONSOLE_SIZE: i32 = 0;

thread_local! {
    static MACHINE: RefCell<Machine> = RefCell::new(Machine::new());
}

pub fn with_machine<T>(action: impl FnOnce(&mut Machine) -> T) -> T {
    MACHINE.with_borrow_mut(action)
}

#[cfg(feature = "entry")]
#[unsafe(no_mangle)]
pub extern "C" fn host_start() {
    crate::worker::start();
}

#[cfg(feature = "entry")]
#[unsafe(no_mangle)]
pub extern "C" fn host_attach() {
    attach();
    report_panics();
    attach_linking(Linking {
        switch_to: Some(wasm_switch_to),
        sched_yield: Some(sched_yield),
        poll_oneoff: Some(poll_oneoff),
        proc_exit: Some(proc_exit),
        ..Linking::default()
    });
    with_machine(|machine| machine.attach_own(OWN_MEMORY));
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_virtio_init(index: i32) -> i32 {
    with_machine(|machine| machine.screen().init(index))
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_virtio_features(device: i32) -> i64 {
    with_machine(|machine| machine.screen().features(device))
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_virtio_set_features(device: i32, features: i64) -> i32 {
    with_machine(|machine| machine.screen().set_features(device, features))
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_virtio_config(device: i32, offset: i32, buffer: i64, length: i32, write: i32) {
    with_machine(|machine| machine.screen().config(device, offset, buffer, length, write));
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_virtio_status(device: i32, status: i32) {
    with_machine(|machine| machine.screen().status(device, status));
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_virtio_queue_max(device: i32, index: i32) -> i32 {
    with_machine(|machine| machine.screen().queue_max(device, index))
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_virtio_queue_set(
    device: i32,
    index: i32,
    num: i32,
    desc: i64,
    avail: i64,
    used: i64,
) -> i32 {
    with_machine(|machine| machine.screen().queue_set(device, index, num, desc, avail, used))
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_virtio_notify(device: i32, index: i32) {
    with_machine(|machine| machine.screen().notify(device, index));
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_virtio_interrupt(device: i32) -> i32 {
    with_machine(|machine| machine.screen().interrupt(device))
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_sound_init() -> i64 {
    with_machine(|machine| machine.sound_init())
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_sound_event(code: u32, rate: u32, channels: u32, format: u32) {
    with_machine(|machine| machine.sound_event(code, rate, channels, format));
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_sound_write(address: u64, bytes: u64) -> i64 {
    with_machine(|machine| machine.sound_write(address, bytes))
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_input_init() -> i64 {
    with_machine(Machine::input_init)
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_input_read(address: u64, max: i64) -> i64 {
    with_machine(|machine| machine.input_read(address, max))
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_input_state(mask: u32) {
    with_machine(|machine| machine.input_state(mask));
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_block_info(device: u32, address: u64) -> i32 {
    with_machine(|machine| machine.block_info(device, address))
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_block_submit(request: u64) -> i32 {
    with_machine(|machine| machine.block_submit(request))
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_block_reap() -> u64 {
    with_machine(|machine| machine.block_reap())
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_net_init(address: u64) -> i64 {
    with_machine(|machine| machine.net_init(address))
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_net_send(address: u64, length: i64) -> i64 {
    with_machine(|machine| machine.net_send(address, length))
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_net_rx_len() -> i64 {
    with_machine(|machine| machine.net_rx_len())
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_net_recv(address: u64, max: i64) -> i64 {
    with_machine(|machine| machine.net_recv(address, max))
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_vsock_init(guest_cid: u32, receive_max: u32) -> i32 {
    with_machine(|machine| machine.vsock_init(guest_cid, receive_max))
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_vsock_send(header: u64, payload: u64, length: u32) -> i32 {
    with_machine(|machine| machine.vsock_send(header, payload, length))
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_vsock_rx_len() -> i32 {
    with_machine(|machine| machine.vsock_rx_len())
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_vsock_recv(buffer: u64, max: u32) -> i32 {
    with_machine(|machine| machine.vsock_recv(buffer, max))
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_vsock_keep(_first: i32, _second: i32) -> i32 {
    FORGOTTEN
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
pub extern "C" fn wasm_dump_stacktrace(buffer: u64, max: u64) {
    with_kernel(|kernel| kernel.dump_stack(buffer, max));
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_driver_console_size() -> i32 {
    NO_CONSOLE_SIZE
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_snapshot_point(_kind: i32, _first: u64, _second: u64, _third: u64) -> i32 {
    ENOSYS_SNAPSHOT
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_init_flag() -> u64 {
    u64::from(with_kernel(Kernel::init_flag))
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_cpu_count() -> u32 {
    with_kernel(Kernel::cpu_count)
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_cpu_start(cpu: u32, idle: u64) -> i32 {
    with_kernel(|kernel| kernel.start_cpu(cpu, idle))
}

#[unsafe(no_mangle)]
pub extern "C" fn kw_host_jit_caps() -> i32 {
    with_kernel(Kernel::jit_capabilities)
}

#[unsafe(no_mangle)]
pub extern "C" fn kw_host_jit_compile(pointer: u64, length: u64, slot: u32, flags: u32) -> i32 {
    with_kernel(|kernel| kernel.jit_compile(pointer, length, slot, flags))
}

#[unsafe(no_mangle)]
pub extern "C" fn kw_host_jit_free(slot: u32) {
    with_kernel(|kernel| kernel.jit_free(slot));
}

#[unsafe(no_mangle)]
pub extern "C" fn args_sizes_get(count_at: u32, size_at: u32) -> u32 {
    with_kernel(|kernel| kernel.wasi_status(|wasi, host| wasi.args_sizes_get(host, count_at, size_at)))
}

#[unsafe(no_mangle)]
pub extern "C" fn args_get(table: u32, block: u32) -> u32 {
    with_kernel(|kernel| kernel.wasi_status(|wasi, host| wasi.args_get(host, table, block)))
}

#[unsafe(export_name = "random_get")]
pub extern "C" fn random_get_call(buffer: u32, length: u32) -> u32 {
    with_kernel(|kernel| kernel.wasi_status(|_, host| device_wasi::random_get(host, buffer, length)))
}

#[unsafe(no_mangle)]
pub extern "C" fn fd_write(descriptor: u32, table: u32, count: u32, written_at: u32) -> u32 {
    with_kernel(|kernel| {
        kernel.wasi_status(|wasi, host| wasi.fd_write(host, descriptor, table, count, written_at))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn fd_read(descriptor: u32, table: u32, count: u32, read_at: u32) -> u32 {
    with_kernel(|kernel| {
        kernel.wasi_status(|wasi, host| wasi.fd_read(host, descriptor, table, count, read_at))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn fd_close(descriptor: u32) -> u32 {
    with_kernel(|kernel| kernel.wasi_status(|wasi, _| wasi.fd_close(descriptor)))
}

#[unsafe(no_mangle)]
pub extern "C" fn fd_filestat_get(descriptor: u32, at: u32) -> u32 {
    with_kernel(|kernel| kernel.wasi_status(|wasi, host| wasi.fd_filestat_get(host, descriptor, at)))
}

#[unsafe(no_mangle)]
pub extern "C" fn fd_prestat_get(descriptor: u32, at: u32) -> u32 {
    with_kernel(|kernel| kernel.wasi_status(|wasi, host| wasi.fd_prestat_get(host, descriptor, at)))
}

#[unsafe(no_mangle)]
pub extern "C" fn path_open(
    directory: u32,
    _directory_flags: u32,
    path: u32,
    path_length: u32,
    oflags: u32,
    _rights_base: u64,
    _rights_inheriting: u64,
    _descriptor_flags: u32,
    opened_at: u32,
) -> u32 {
    with_kernel(|kernel| {
        kernel.wasi_status(|wasi, host| wasi.path_open(host, directory, path, path_length, oflags, opened_at))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn clock_time_get(id: u32, _precision: u64, time: u32) -> u32 {
    with_kernel(|kernel| kernel.clock_time_get(id, time))
}

#[unsafe(no_mangle)]
pub extern "C" fn poll_oneoff(subscriptions: u32, events: u32, count: u32, count_at: u32) -> i32 {
    with_kernel(|kernel| kernel.poll_oneoff(subscriptions, events, count, count_at))
}

#[unsafe(no_mangle)]
pub extern "C" fn proc_exit(code: i32) -> i32 {
    with_kernel(|kernel| kernel.exit_from_kernel(code))
}
