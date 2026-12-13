use host_core::{Handle, MessageKind, Wire};

use crate::abi::buffers::{copy_from_memory, copy_to_memory, must};
use crate::js::{self, Arg, Js, Value};

const WORKER: &str = "Worker";
const WORKER_ENTRY: &str = "start.js?host=machine.wasm";
const CPU_ENTRY: &str = "start.js?host=cpu.wasm&init=message";
const WORKER_NAME: &str = "bekernel";
const CPU_NAME_PREFIX: &str = "bekernel-cpu";
const TYPE: &str = "type";
const MODULE: &str = "module";
const NAME: &str = "name";
const ADD_LISTENER: &str = "addEventListener";
const MESSAGE: &str = "message";
const MESSAGE_ERROR: &str = "messageerror";
const ERROR: &str = "error";
const POST_MESSAGE: &str = "postMessage";
const TERMINATE: &str = "terminate";
const DATA: &str = "data";
const KIND: &str = "kind";
const BYTES: &str = "bytes";
const OBJECTS: &str = "objects";
const MESSAGE_MEMBER: &str = "message";
const PREVENT_DEFAULT: &str = "preventDefault";
const ARRAY_BUFFER: &str = "ArrayBuffer";
const SHARED_ARRAY_BUFFER: &str = "SharedArrayBuffer";
const MESSAGE_CHANNEL: &str = "MessageChannel";
const ATOMICS: &str = "Atomics";
const CROSS_ORIGIN_ISOLATED: &str = "crossOriginIsolated";
const WORKER_CLASS: &str = "Worker";
const ERROR_CLASS: &str = "Error";
const PORT_ONE: &str = "port1";
const PORT_TWO: &str = "port2";
const CLOSE: &str = "close";
const PROBE_BYTES: usize = 8;
const KINDS: [&str; 6] = ["running", "err", "log", "exit", "fatal", "trap"];
const KIND_NAME: &str = "t";
const CODE: &str = "code";
const TEXT_MEMBERS: [(&str, &str); 4] =
    [("err", "bytes"), ("log", "msg"), ("fatal", "msg"), ("trap", "error")];
const BYTES_KIND: &str = "err";
const FIRST_OBJECT: usize = 0;
const NO_OBJECT: u32 = 0;
const SLICE: &str = "slice";
const TEXT_DECODER: &str = "TextDecoder";
const DECODE: &str = "decode";
const CPU_INIT: [&str; 9] =
    ["cpu", "idle", "module", "memory", "cpus", "initFlag", "irqWord0", "epochMs", "console"];
const PERFORMANCE: &str = "performance";
const INIT_MEMBER: &str = "init";
const TIME_ORIGIN: &str = "timeOrigin";
const MESSAGE_FAILED: u32 = 0;
const WORKER_FAILED: u32 = 1;
const FAILURE_KIND_BITS: u32 = 1;
const FAILURE_KIND_MASK: u32 = (1 << FAILURE_KIND_BITS) - 1;
const MESSAGE_FAILED_TEXT: &str = "a message could not be read (the structured clone failed)";
const WORKER_FAILED_TEXT: &str = "the worker did not start (its script could not be loaded or failed)";

fn worker_url(entry: &'static str) -> Result<String, Value> {
    super::resolve_loader_url(entry)
}

fn module_options(name: &str) -> Result<Value, Value> {
    let options = js::object()?;
    options.set(TYPE, MODULE)?;
    options.set(NAME, name)?;
    Ok(options)
}

fn listen(target: Handle, tag: u32, extra: u32, with_errors: bool) -> Result<(), Value> {
    let message = js::callback(tag, false, extra);
    target.call(ADD_LISTENER, &[Arg::from(MESSAGE), Arg::from(&message)])?;
    let unreadable = js::callback(tag, true, extra << FAILURE_KIND_BITS | MESSAGE_FAILED);
    target.call(ADD_LISTENER, &[Arg::from(MESSAGE_ERROR), Arg::from(&unreadable)])?;
    if with_errors {
        let broken = js::callback(tag, true, extra << FAILURE_KIND_BITS | WORKER_FAILED);
        target.call(ADD_LISTENER, &[Arg::from(ERROR), Arg::from(&broken)])?;
    }
    Ok(())
}

pub fn spawn_worker(tag: u32) -> Result<Handle, Handle> {
    start_worker(tag).map_err(Value::into_handle)
}

fn start_worker(tag: u32) -> Result<Handle, Value> {
    let url = worker_url(WORKER_ENTRY)?;
    let worker =
        js::construct_fresh(WORKER, &[Arg::from(url.as_str()), Arg::from(&module_options(WORKER_NAME)?)])?;
    listen(worker.handle(), tag, 0, true)?;
    Ok(worker.into_handle())
}

#[must_use]
pub fn own_endpoint(tag: u32) -> Handle {
    must(listen(js::GLOBAL, tag, 0, false).map(|()| js::array_of(&[])));
    js::duplicate(js::GLOBAL)
}

#[must_use]
pub fn failure_of(event: Handle, extra: u32) -> Handle {
    let worker_failed = extra & FAILURE_KIND_MASK == WORKER_FAILED;
    let reason = if worker_failed {
        let _ = event.call(PREVENT_DEFAULT, &[]);
        event.get(MESSAGE_MEMBER).ok().map(|message| message.text()).filter(|text| !text.is_empty())
    } else {
        None
    };
    let default = if worker_failed { WORKER_FAILED_TEXT } else { MESSAGE_FAILED_TEXT };
    let reason = reason.unwrap_or_else(|| default.to_owned());
    must(js::construct_global(ERROR_CLASS, &[Arg::from(reason.as_str())])).into_handle()
}

pub fn terminate_endpoint(endpoint: Handle) {
    must(endpoint.call(TERMINATE, &[]));
}

pub fn post_message(endpoint: Handle, wire: &Wire) {
    let bytes = must(js::construct_global(ARRAY_BUFFER, &[Arg::from(wire.bytes.len())]));
    if !wire.bytes.is_empty() {
        copy_from_memory(bytes.handle(), 0, js::OWN_MEMORY, &wire.bytes);
    }
    let objects = wire.objects.map(|handle| if handle.raw() == NO_OBJECT { js::UNDEFINED } else { handle });
    let carried = objects.iter().enumerate().filter(|(index, _)| wire.transfer & (1 << index) != 0);
    let transfers: Vec<Handle> =
        std::iter::once(bytes.handle()).chain(carried.map(|(_, object)| *object)).collect();
    let record = must(js::object());
    must(record.set(KIND, wire.kind));
    must(record.set(BYTES, &bytes));
    must(record.set(OBJECTS, &js::array_of(&objects)));
    must(endpoint.call(POST_MESSAGE, &[Arg::from(&record), Arg::from(&js::array_of(&transfers))]));
}

#[must_use]
pub const fn failure_cpu(extra: u32) -> u32 {
    extra >> FAILURE_KIND_BITS
}

#[must_use]
pub fn event_data(event: Handle) -> Option<Value> {
    event.get(DATA).ok()
}

#[must_use]
pub fn message_kind_of(data: Handle) -> u32 {
    data.get(KIND).map_or(0, |kind| device_kit::number::exact_u32(kind.number()).unwrap_or_default())
}

#[must_use]
pub fn message_bytes(data: Handle) -> Vec<u8> {
    let Ok(bytes) = data.get(BYTES) else { return Vec::new() };
    let length = usize::try_from(js::byte_length(bytes.handle())).unwrap_or_default();
    let mut copy = vec![0; length];
    if length > 0 {
        copy_to_memory(js::OWN_MEMORY, &mut copy, bytes.handle(), FIRST_OBJECT);
    }
    copy
}

#[must_use]
pub fn message_object_at(data: Handle, index: usize) -> Handle {
    let found = data.get(OBJECTS).and_then(|objects| objects.get_at(index));
    found.ok().filter(|object| !object.is_undefined()).map_or(Handle::new(0), Value::into_handle)
}

#[derive(Debug, Clone, Copy)]
pub struct CpuStart {
    pub tag: u32,
    pub cpu: u32,
    pub idle: u64,
    pub module: Handle,
    pub memory: Handle,
    pub cpus: u32,
    pub init_flag: u32,
    pub irq_word: u32,
    pub console: Handle,
}

fn cpu_init(start: &CpuStart) -> Result<Value, Value> {
    let init = js::object()?;
    let origin = js::global(PERFORMANCE).get(TIME_ORIGIN)?;
    let [cpu, idle, module, memory, cpus, init_flag, irq_word, epoch, console] = CPU_INIT;
    init.set(cpu, start.cpu)?;
    init.set(idle, &js::bigint(i64::from_ne_bytes(start.idle.to_ne_bytes())))?;
    init.set(module, start.module)?;
    init.set(memory, start.memory)?;
    init.set(cpus, start.cpus)?;
    init.set(init_flag, start.init_flag)?;
    init.set(irq_word, start.irq_word)?;
    init.set(epoch, &origin)?;
    init.set(console, start.console)?;
    Ok(init)
}

#[derive(Debug, Clone, Copy)]
pub struct CpuInit {
    pub cpu: u32,
    pub idle: u64,
    pub module: Handle,
    pub memory: Handle,
    pub cpus: u32,
    pub init_flag: u32,
    pub irq_word: u32,
    pub console: Handle,
    pub clock_offset: f64,
}

fn count_member(init: &Value, name: &'static str) -> Result<u32, Value> {
    Ok(device_kit::number::exact_u32(init.get(name)?.number()).unwrap_or_default())
}

fn cpu_init_of_attachment() -> Result<CpuInit, Value> {
    let init = js::ATTACHMENT.get(INIT_MEMBER)?;
    let [cpu, idle, module, memory, cpus, init_flag, irq_word, epoch, console] = CPU_INIT;
    let origin = js::global(PERFORMANCE).get(TIME_ORIGIN)?.number();
    Ok(CpuInit {
        cpu: count_member(&init, cpu)?,
        idle: u64::from_ne_bytes(js::int64(&init.get(idle)?).to_ne_bytes()),
        module: init.get(module)?.into_handle(),
        memory: init.get(memory)?.into_handle(),
        cpus: count_member(&init, cpus)?,
        init_flag: count_member(&init, init_flag)?,
        irq_word: count_member(&init, irq_word)?,
        console: init.get(console)?.into_handle(),
        clock_offset: origin - init.get(epoch)?.number(),
    })
}

pub fn read_cpu_init() -> Result<CpuInit, Handle> {
    cpu_init_of_attachment().map_err(Value::into_handle)
}

pub fn spawn_cpu(start: CpuStart) -> Result<Handle, Handle> {
    start_cpu(&start).map_err(Value::into_handle)
}

fn start_cpu(start: &CpuStart) -> Result<Handle, Value> {
    let url = worker_url(CPU_ENTRY)?;
    let name = format!("{CPU_NAME_PREFIX}{}", start.cpu);
    let worker = js::construct_fresh(WORKER, &[Arg::from(url.as_str()), Arg::from(&module_options(&name)?)])?;
    worker.call(POST_MESSAGE, &[Arg::from(&cpu_init(start)?)])?;
    listen(worker.handle(), start.tag, start.cpu, true)?;
    Ok(worker.into_handle())
}

pub fn terminate_cpu(endpoint: Handle) {
    terminate_endpoint(endpoint);
}

#[must_use]
pub fn cpu_support() -> host_core::CpuSupport {
    host_core::CpuSupport {
        shared_memory: shared_memory_available(),
        workers: js::GLOBAL.has(WORKER_CLASS),
        wait_async: super::has_wait_async(),
    }
}

fn shared_memory_available() -> bool {
    let isolated = js::GLOBAL.get(CROSS_ORIGIN_ISOLATED).ok();
    let blocked = isolated.is_some_and(|value| !value.is_undefined() && !value.truthy());
    js::GLOBAL.has(SHARED_ARRAY_BUFFER) && !blocked
}

#[must_use]
pub fn is_isolated() -> bool {
    js::GLOBAL.get(CROSS_ORIGIN_ISOLATED).is_ok_and(|value| value.truthy())
}

#[must_use]
pub fn can_share_memory() -> bool {
    if !js::GLOBAL.has(SHARED_ARRAY_BUFFER) || !js::GLOBAL.has(ATOMICS) {
        return false;
    }
    if !js::GLOBAL.has(MESSAGE_CHANNEL) {
        return true;
    }
    probe_shared_posting().unwrap_or(false)
}

fn probe_shared_posting() -> Result<bool, Value> {
    let channel = js::construct_global(MESSAGE_CHANNEL, &[])?;
    let first = channel.get(PORT_ONE)?;
    let second = channel.get(PORT_TWO)?;
    let probe = js::construct_global(SHARED_ARRAY_BUFFER, &[Arg::from(PROBE_BYTES)])?;
    let posted = first.call(POST_MESSAGE, &[Arg::from(&probe)]).is_ok();
    let _ = first.call(CLOSE, &[]);
    let _ = second.call(CLOSE, &[]);
    Ok(posted)
}

pub fn post_cpu_bytes(kind: MessageKind, bytes: &[u8]) {
    let name = KINDS[kind.code() as usize];
    let record = must(js::object());
    must(record.set(KIND_NAME, name));
    let member = TEXT_MEMBERS.iter().find(|(kind_name, _)| *kind_name == name).map(|(_, member)| *member);
    let Some(member) = member else { return };
    if name == BYTES_KIND {
        let view = must(js::own_view(bytes.as_ptr().addr(), bytes.len()));
        must(record.set(member, &must(view.call(SLICE, &[]))));
    } else {
        must(record.set(member, String::from_utf8_lossy(bytes).as_ref()));
    }
    must(js::GLOBAL.call(POST_MESSAGE, &[Arg::from(&record)]));
}

pub fn post_cpu_code(kind: MessageKind, code: i32) {
    let record = must(js::object());
    must(record.set(KIND_NAME, KINDS[kind.code() as usize]));
    must(record.set(CODE, code));
    must(js::GLOBAL.call(POST_MESSAGE, &[Arg::from(&record)]));
}

#[must_use]
pub fn cpu_message_kind_of(message: Handle) -> Option<MessageKind> {
    let name = message.get(KIND_NAME).ok()?.text();
    let index = KINDS.iter().position(|kind| *kind == name)?;
    MessageKind::from_code(u32::try_from(index).ok()?)
}

#[must_use]
pub fn cpu_message_code_of(message: Handle) -> i32 {
    #[expect(clippy::cast_possible_truncation)]
    let code = message.get(CODE).map_or(0.0, |code| code.number()) as i32;
    code
}

#[must_use]
pub fn cpu_message_text_of(message: Handle) -> String {
    let Ok(name) = message.get(KIND_NAME).map(|name| name.text()) else { return String::new() };
    let member = TEXT_MEMBERS.iter().find(|(kind_name, _)| *kind_name == name).map(|(_, member)| *member);
    let Some(value) = member.and_then(|member| message.get(member).ok()) else { return String::new() };
    if value.instance_of("Uint8Array") {
        let decoded = js::construct_global(TEXT_DECODER, &[])
            .and_then(|decoder| decoder.call(DECODE, &[Arg::from(&value)]));
        return decoded.map_or_default(|text| text.text());
    }
    value.text()
}
