use std::cell::Cell;

use device_kit::number::exact_u64;
use host_core::Handle;

use crate::abi::raw;
use crate::js::{self, Arg, HOST, Js, LOADER, Outcome, UNDEFINED, Value};

const WEB_ASSEMBLY: &str = "WebAssembly";
const MODULE: &str = "Module";
const IMPORTS: &str = "imports";
const INSTANTIATE: &str = "instantiate";
const SUSPENDING: &str = "Suspending";
const FUNCTION: &str = "Function";
const PROTOTYPE: &str = "prototype";
const BIND: &str = "bind";
const ERROR: &str = "Error";
const LENGTH: &str = "length";
const KIND: &str = "kind";
const MODULE_MEMBER: &str = "module";
const NAME: &str = "name";
const FUNCTION_KIND: &str = "function";
const MEMORY: &str = "memory";
const ENVIRONMENT: &str = "env";
const ADAPTER_PREFIX: &str = "js_suspend_";
const UNSUPPORTED_ADAPTER: &str = "js_unsupported";
const MISSING_SEPARATOR: &str = ", ";
const NOT_REGISTERED: u32 = 0;

pub type PollOneoff = extern "C" fn(u32, u32, u32, u32) -> i32;
pub type ProcExit = extern "C" fn(i32) -> i32;
pub type SwitchTo = extern "C" fn(i64, i64, i32, i32) -> i32;
pub type SchedYield = extern "C" fn() -> i32;
pub type Unsupported = extern "C" fn(u32) -> i32;

#[derive(Debug, Clone, Copy, Default)]
pub struct Linking {
    pub poll_oneoff: Option<PollOneoff>,
    pub proc_exit: Option<ProcExit>,
    pub switch_to: Option<SwitchTo>,
    pub sched_yield: Option<SchedYield>,
    pub unsupported: Option<Unsupported>,
}

thread_local! {
    static SERVES_UNSUPPORTED: Cell<bool> = const { Cell::new(false) };
}

fn table_index(function: usize) -> u32 {
    u32::try_from(function).unwrap_or(NOT_REGISTERED)
}

pub fn attach_linking(linking: Linking) {
    let poll = linking.poll_oneoff.map_or(NOT_REGISTERED, |function| table_index(function as usize));
    let exit = linking.proc_exit.map_or(NOT_REGISTERED, |function| table_index(function as usize));
    let switch = linking.switch_to.map_or(NOT_REGISTERED, |function| table_index(function as usize));
    let turn = linking.sched_yield.map_or(NOT_REGISTERED, |function| table_index(function as usize));
    raw::js_set_suspenders(poll, exit, switch, turn);
    if let Some(unsupported) = linking.unsupported {
        raw::js_set_unsupported(table_index(unsupported as usize));
        SERVES_UNSUPPORTED.set(true);
    }
}

fn bound(function: &Value, arguments: &[Arg<'_>]) -> Outcome {
    let bind = js::global(FUNCTION).get(PROTOTYPE)?.get(BIND)?;
    let mut all = vec![Arg::Handle(UNDEFINED)];
    all.extend_from_slice(arguments);
    js::apply(bind.handle(), function.handle(), &all)
}

fn suspending(name: &str) -> Result<Option<Value>, Value> {
    let adapter = LOADER.get_text(&format!("{ADAPTER_PREFIX}{name}"))?;
    if adapter.is_undefined() {
        return Ok(None);
    }
    let callable = bound(&adapter, &[])?;
    js::construct_in(WEB_ASSEMBLY, SUSPENDING, &[Arg::from(&callable)]).map(Some)
}

fn unsupported(owner: &str, name: &str) -> Result<Option<Value>, Value> {
    if !SERVES_UNSUPPORTED.get() {
        return Ok(None);
    }
    let call = format!("{owner}.{name}");
    let message = format!("{call} is served by CPU 0 only");
    let adapter = LOADER.get(UNSUPPORTED_ADAPTER)?;
    bound(&adapter, &[Arg::from(call.as_str()), Arg::from(message.as_str())]).map(Some)
}

fn provided(owner: &str, name: &str) -> Result<Option<Value>, Value> {
    let exported = HOST.get_text(name)?;
    if exported.is_undefined() {
        return unsupported(owner, name);
    }
    match suspending(name)? {
        Some(wrapped) => Ok(Some(wrapped)),
        None => Ok(Some(exported)),
    }
}

fn count_of(list: &Value) -> Result<usize, Value> {
    let count = list.get(LENGTH)?.number();
    Ok(exact_u64(count).and_then(|count| usize::try_from(count).ok()).unwrap_or_default())
}

fn place(linked: &Value, owner: &str, name: &str, function: &Value) -> Result<(), Value> {
    let existing = linked.get_text(owner)?;
    let namespace = if existing.is_undefined() {
        let created = js::object()?;
        linked.set_text(owner, &created)?;
        created
    } else {
        existing
    };
    namespace.set_text(name, function)
}

fn refusal(missing: &[String]) -> Value {
    let text = format!("the host does not provide the kernel imports {}", missing.join(MISSING_SEPARATOR));
    js::construct_global(ERROR, &[Arg::from(text.as_str())]).unwrap_or_else(|error| error)
}

fn link_kernel(module: Handle, memory: Handle) -> Outcome {
    let listed = js::global(WEB_ASSEMBLY).get(MODULE)?.call(IMPORTS, &[Arg::Handle(module)])?;
    let linked = js::object()?;
    let environment = js::object()?;
    environment.set(MEMORY, memory)?;
    linked.set_text(ENVIRONMENT, &environment)?;
    let mut missing = Vec::new();
    for index in 0..count_of(&listed)? {
        let entry = listed.get_at(index)?;
        if entry.get(KIND)?.text() != FUNCTION_KIND {
            continue;
        }
        let owner = entry.get(MODULE_MEMBER)?.text();
        let name = entry.get(NAME)?.text();
        match provided(&owner, &name)? {
            Some(function) => place(&linked, &owner, &name, &function)?,
            None => missing.push(format!("{owner}.{name}")),
        }
    }
    if missing.is_empty() { Ok(linked) } else { Err(refusal(&missing)) }
}

pub fn start_instantiate(module: Handle, memory: Handle, tag: u32) {
    let instantiated = link_kernel(module, memory).and_then(|imports| {
        js::global(WEB_ASSEMBLY).call(INSTANTIATE, &[Arg::Handle(module), Arg::from(&imports)])
    });
    js::settle(instantiated, tag);
}
