use host_core::Handle;

use crate::abi::buffers::{copy_from_memory, must};
use crate::js::{self, Arg, Js, Value};

const WEB_ASSEMBLY: &str = "WebAssembly";
const MEMORY: &str = "Memory";
const MODULE: &str = "Module";
const IMPORTS: &str = "imports";
const CUSTOM_SECTIONS: &str = "customSections";
const COMPILE: &str = "compile";
const VALIDATE: &str = "validate";
const EXPORTS: &str = "exports";
const INITIAL: &str = "initial";
const MAXIMUM: &str = "maximum";
const SHARED: &str = "shared";
const KIND: &str = "kind";
const MEMORY_KIND: &str = "memory";
const MODULE_MEMBER: &str = "module";
const NAME: &str = "name";
const VALUE: &str = "value";
const GROW: &str = "grow";
const GET: &str = "get";
const SET: &str = "set";
const LENGTH: &str = "length";
const FUNCTION: &str = "Function";
const SUSPENDING: &str = "Suspending";
const PROMISING: &str = "promising";
const ERROR: &str = "Error";
const STACK: &str = "stack";
const ARRAY_BUFFER: &str = "ArrayBuffer";
const TRANSFER: &str = "transfer";
const FINALIZATION_REGISTRY: &str = "FinalizationRegistry";
const REGISTER: &str = "register";
const SIMD_PROBE: [u8; 31] = [
    0, 97, 115, 109, 1, 0, 0, 0, 1, 5, 1, 96, 0, 1, 123, 3, 2, 1, 0, 10, 10, 1, 8, 0, 65, 0, 253, 15, 253,
    98, 11,
];
const NUL: u8 = 0;
const NO_PREVIOUS: u32 = 0;

pub fn new_memory(pages: u32, shared: bool) -> Result<Handle, Handle> {
    build_memory(pages, shared).map_err(Value::into_handle)
}

fn build_memory(pages: u32, shared: bool) -> Result<Handle, Value> {
    let options = js::object()?;
    options.set(INITIAL, pages)?;
    options.set(MAXIMUM, pages)?;
    options.set(SHARED, shared)?;
    Ok(js::construct_in(WEB_ASSEMBLY, MEMORY, &[Arg::from(&options)])?.into_handle())
}

fn module_imports(module: Handle) -> Option<(usize, Value)> {
    let listed = js::global(WEB_ASSEMBLY)
        .get(MODULE)
        .and_then(|class| class.call(IMPORTS, &[Arg::Handle(module)]))
        .ok()?;
    let count = listed.get(LENGTH).ok()?.number();
    Some((device_kit::number::exact_u64(count).and_then(|count| usize::try_from(count).ok())?, listed))
}

fn any_import(module: Handle, wanted: impl Fn(Handle) -> bool) -> bool {
    let Some((count, listed)) = module_imports(module) else { return false };
    (0..count).any(|index| listed.get_at(index).is_ok_and(|entry| wanted(entry.handle())))
}

#[must_use]
pub fn module_imports_function(module: Handle, owner: &str, name: &str) -> bool {
    any_import(module, |entry| {
        let member = |key: &'static str| entry.get(key).map_or_default(|value| value.text());
        member(MODULE_MEMBER) == owner && member(NAME) == name
    })
}

#[must_use]
pub fn module_imports_a_memory(module: Handle) -> bool {
    any_import(module, |entry| entry.get(KIND).is_ok_and(|kind| kind.text() == MEMORY_KIND))
}

#[must_use]
pub fn custom_section_of(module: Handle, name: &str) -> Option<Handle> {
    let class = js::global(WEB_ASSEMBLY).get(MODULE).ok()?;
    let sections = class.call(CUSTOM_SECTIONS, &[Arg::Handle(module), Arg::from(name)]).ok()?;
    let first = sections.get_at(0).ok()?;
    (!first.is_undefined()).then(|| first.into_handle())
}

pub fn start_compile(bytes: &[u8], tag: u32) {
    let view = must(js::own_view(bytes.as_ptr().addr(), bytes.len()));
    js::settle(js::global(WEB_ASSEMBLY).call(COMPILE, &[Arg::from(&view)]), tag);
}

fn exported(instance: Handle, name: &str) -> Option<Value> {
    let found = instance.get(EXPORTS).ok()?.get_text(name).ok()?;
    (!found.is_undefined()).then_some(found)
}

#[must_use]
pub fn global_of(instance: Handle, name: &str) -> Option<f64> {
    let exported = exported(instance, name)?;
    (exported.has(VALUE) && !exported.instance_of(FUNCTION))
        .then(|| exported.get(VALUE).map_or(f64::NAN, |value| value.number()))
}

#[must_use]
pub fn table_of(instance: Handle, name: &str) -> Option<Handle> {
    let exported = exported(instance, name)?;
    (exported.has(GROW) && exported.has(GET) && exported.has(SET) && exported.has(LENGTH))
        .then(|| exported.into_handle())
}

#[must_use]
pub fn exports_function(instance: Handle, name: &str) -> bool {
    exported(instance, name).is_some_and(|exported| exported.instance_of(FUNCTION))
}

#[must_use]
pub fn has_jspi() -> bool {
    let namespace = js::global(WEB_ASSEMBLY);
    namespace.has(SUSPENDING) && namespace.has(PROMISING)
}

pub fn dump_stack(guest: Handle, address: u32, capacity: u32) {
    let stack = js::construct_global(ERROR, &[])
        .and_then(|error| error.get(STACK))
        .map_or_default(|stack| stack.text());
    let room = usize::try_from(capacity).unwrap_or_default().saturating_sub(1);
    let mut bytes = stack.into_bytes();
    bytes.truncate(room);
    bytes.push(NUL);
    copy_from_memory(guest, address as usize, js::OWN_MEMORY, &bytes);
}

#[must_use]
pub fn has_simd() -> bool {
    let probe = js::own_view(SIMD_PROBE.as_ptr().addr(), SIMD_PROBE.len());
    probe
        .and_then(|view| js::global(WEB_ASSEMBLY).call(VALIDATE, &[Arg::from(&view)]))
        .is_ok_and(|valid| valid.truthy())
}

#[must_use]
pub fn has_tail_calls() -> bool {
    let probe = js::own_view(host_core::TAIL_CALL_PROBE.as_ptr().addr(), host_core::TAIL_CALL_PROBE.len());
    probe
        .and_then(|view| js::global(WEB_ASSEMBLY).call(VALIDATE, &[Arg::from(&view)]))
        .is_ok_and(|valid| valid.truthy())
}

#[must_use]
pub fn pressure_with(bytes: f64) -> bool {
    let Ok(buffer) = js::construct_global(ARRAY_BUFFER, &[Arg::from(bytes)]) else { return false };
    if buffer.has(TRANSFER) {
        return buffer.call(TRANSFER, &[Arg::from(NO_PREVIOUS)]).is_ok();
    }
    true
}

thread_local! {
    static REGISTRY: std::cell::Cell<Option<Handle>> = const { std::cell::Cell::new(None) };
}

pub fn watch_collection(tag: u32) {
    let callback = js::callback(tag, false, 0);
    let registry = must(js::construct_global(FINALIZATION_REGISTRY, &[Arg::from(&callback)]));
    REGISTRY.set(Some(registry.into_handle()));
}

pub(crate) fn register_collectable(module: Handle) {
    if let Some(registry) = REGISTRY.get() {
        let _ = registry.call(REGISTER, &[Arg::Handle(module), Arg::from(NO_PREVIOUS)]);
    }
}
