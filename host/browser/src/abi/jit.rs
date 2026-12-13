use host_core::Handle;

use crate::js::{self, Arg, Js, Value};

const WEB_ASSEMBLY: &str = "WebAssembly";
const MODULE: &str = "Module";
const INSTANCE: &str = "Instance";
const EXPORTS: &str = "exports";
const EXPORT_NAME: &str = "f";
const ENVIRONMENT: &str = "env";
const MEMORY: &str = "memory";
const TABLE: &str = "table";
const LENGTH: &str = "length";
const GET: &str = "get";
const SET: &str = "set";
const SLICE: &str = "slice";
const FUNCTION: &str = "Function";
const SHARED_ARRAY_BUFFER: &str = "SharedArrayBuffer";
const NO_EXPORT_TEXT: &str = "the module does not export the function f";
const ERROR: &str = "Error";
const WARM_ARGUMENTS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockInstall {
    Saved(Option<Handle>),
    BadSlot,
    Failed(Handle),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockRequest {
    pub table: Handle,
    pub memory: Handle,
    pub pointer: u32,
    pub length: u32,
    pub slot: u32,
    pub warm: bool,
    pub replaces: bool,
}

fn bytes_of(request: &BlockRequest) -> Result<Value, Value> {
    let source = js::buffer_of(request.memory)?;
    let view = js::view_of(request.memory, request.pointer as usize, request.length as usize)?;
    if source.instance_of(SHARED_ARRAY_BUFFER) { view.call(SLICE, &[]) } else { Ok(view) }
}

fn slot_is_usable(request: &BlockRequest) -> Result<bool, Value> {
    let table = request.table;
    if f64::from(request.slot) >= table.get(LENGTH)?.number() {
        return Ok(false);
    }
    if request.replaces {
        return Ok(true);
    }
    let current = table.call(GET, &[Arg::from(request.slot)])?;
    Ok(current.instance_of(FUNCTION))
}

fn compile_block(request: &BlockRequest) -> Result<(Value, Value), Value> {
    let module = js::construct_in(WEB_ASSEMBLY, MODULE, &[Arg::from(&bytes_of(request)?)])?;
    let environment = js::object()?;
    environment.set(MEMORY, request.memory)?;
    environment.set(TABLE, request.table)?;
    let imports = js::object()?;
    imports.set(ENVIRONMENT, &environment)?;
    let instance = js::construct_in(WEB_ASSEMBLY, INSTANCE, &[Arg::from(&module), Arg::from(&imports)])?;
    let compiled = instance.get(EXPORTS)?.get(EXPORT_NAME)?;
    if !compiled.instance_of(FUNCTION) {
        return Err(js::construct_global(ERROR, &[Arg::from(NO_EXPORT_TEXT)])?);
    }
    Ok((module, compiled))
}

fn warm(compiled: &Value) -> Result<(), Value> {
    let zero = js::bigint(0);
    let arguments = [Arg::from(&zero); WARM_ARGUMENTS];
    js::apply(compiled.handle(), js::UNDEFINED, &arguments).map(drop)
}

fn install(request: &BlockRequest) -> Result<BlockInstall, Value> {
    if !slot_is_usable(request)? {
        return Ok(BlockInstall::BadSlot);
    }
    let (module, compiled) = compile_block(request)?;
    if request.warm {
        warm(&compiled)?;
    }
    let previous =
        if request.replaces { None } else { Some(request.table.call(GET, &[Arg::from(request.slot)])?) };
    request.table.call(SET, &[Arg::from(request.slot), Arg::from(&compiled)])?;
    super::register_collectable(module.handle());
    let saved = previous.filter(|previous| !previous.is_undefined()).map(Value::into_handle);
    Ok(BlockInstall::Saved(saved))
}

#[must_use]
pub fn install_block(request: BlockRequest) -> BlockInstall {
    install(&request).unwrap_or_else(|error| BlockInstall::Failed(error.into_handle()))
}

pub fn restore_block(table: Handle, slot: u32, saved: Option<Handle>) {
    let restored = saved.unwrap_or(js::UNDEFINED);
    let _ = table.call(SET, &[Arg::from(slot), Arg::Handle(restored)]);
    if let Some(saved) = saved {
        js::release(saved);
    }
}
