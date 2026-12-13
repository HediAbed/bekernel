use std::cell::RefCell;

use host_core::Handle;

use super::Bridge;
use crate::abi::kernel::custom_section_of;
use crate::js::{self, ATTACHMENT, Arg, Js, LOADER, OWN_MEMORY, Value};

const WEB_ASSEMBLY: &str = "WebAssembly";
const MODULE: &str = "Module";
const INSTANCE: &str = "Instance";
const MEMORY: &str = "Memory";
const SHARED_ARRAY_BUFFER: &str = "SharedArrayBuffer";
const SHARED_SECTION: &str = "bridge-shared";
const PRIVATE_SECTION: &str = "bridge-private";
const HOST_MEMBER: &str = "host";
const ENVIRONMENT: &str = "env";
const GUEST: &str = "guest";
const OWN: &str = "own";
const RING: &str = "ring";
const EXPORTS: &str = "exports";
const FUNCTIONS: &str = "functions";
const GROW: &str = "grow";
const SET: &str = "set";
const FUNCTION: &str = "Function";
const INITIAL: &str = "initial";
const MAXIMUM: &str = "maximum";
const SHARED: &str = "shared";
const NAME_SEPARATOR: char = '\n';
const IDLE_RING_PAGES: u32 = 1;
const ERROR: &str = "Error";

#[derive(Debug, Default)]
struct State {
    shared_module: Option<Handle>,
    private_module: Option<Handle>,
    idle_ring: Option<Handle>,
    first_slot: Option<u32>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn failure(text: &str) -> Value {
    js::construct_global(ERROR, &[Arg::from(text)]).unwrap_or_else(|error| error)
}

fn bridge_module(shared: bool) -> Result<Handle, Value> {
    let cached = STATE.with_borrow(|state| if shared { state.shared_module } else { state.private_module });
    if let Some(module) = cached {
        return Ok(module);
    }
    let name = if shared { SHARED_SECTION } else { PRIVATE_SECTION };
    let host = ATTACHMENT.get(HOST_MEMBER)?;
    let section = custom_section_of(host.handle(), name)
        .ok_or_else(|| failure(&format!("the kernel worker module does not contain the section {name}")))?;
    let section = Value::adopt(section);
    let module = js::construct_in(WEB_ASSEMBLY, MODULE, &[Arg::from(&section)])?.into_handle();
    STATE.with_borrow_mut(|state| {
        *(if shared { &mut state.shared_module } else { &mut state.private_module }) = Some(module);
    });
    Ok(module)
}

fn idle_ring() -> Result<Handle, Value> {
    if let Some(ring) = STATE.with_borrow(|state| state.idle_ring) {
        return Ok(ring);
    }
    let options = js::object()?;
    options.set(INITIAL, IDLE_RING_PAGES)?;
    options.set(MAXIMUM, IDLE_RING_PAGES)?;
    options.set(SHARED, true)?;
    let ring = js::construct_in(WEB_ASSEMBLY, MEMORY, &[Arg::from(&options)])?.into_handle();
    STATE.with_borrow_mut(|state| state.idle_ring = Some(ring));
    Ok(ring)
}

fn first_slot(table: &Value, count: usize) -> Result<u32, Value> {
    if let Some(first) = STATE.with_borrow(|state| state.first_slot) {
        return Ok(first);
    }
    let first =
        device_kit::number::exact_u32(table.call(GROW, &[Arg::from(count)])?.number()).unwrap_or_default();
    STATE.with_borrow_mut(|state| state.first_slot = Some(first));
    Ok(first)
}

fn attach(guest: Handle, ring: Option<Handle>, names: &str) -> Result<Bridge, Value> {
    let shared = js::buffer_of(guest)?.instance_of(SHARED_ARRAY_BUFFER);
    let module = bridge_module(shared)?;
    let ring = match ring {
        Some(ring) => ring,
        None => idle_ring()?,
    };
    let environment = js::object()?;
    environment.set(GUEST, guest)?;
    environment.set(OWN, OWN_MEMORY)?;
    environment.set(RING, ring)?;
    let imports = js::object()?;
    imports.set(ENVIRONMENT, &environment)?;
    let instance = js::construct_in(WEB_ASSEMBLY, INSTANCE, &[Arg::Handle(module), Arg::from(&imports)])?;
    let exports = instance.get(EXPORTS)?;
    let table = LOADER.get(FUNCTIONS)?;
    let wanted: Vec<&str> = names.split(NAME_SEPARATOR).collect();
    let first = first_slot(&table, wanted.len())?;
    for (index, name) in wanted.iter().enumerate() {
        let function = exports.get_text(name)?;
        if !function.instance_of(FUNCTION) {
            return Err(failure(&format!("the bridge does not provide {name}")));
        }
        let slot = first as usize + index;
        table.call(SET, &[Arg::from(slot), Arg::from(&function)])?;
    }
    Ok(Bridge { first: first as usize })
}

pub fn attach_bridge(guest: Handle, ring: Option<Handle>, names: &str) -> Result<Bridge, Handle> {
    attach(guest, ring, names).map_err(Value::into_handle)
}
