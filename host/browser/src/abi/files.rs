use device_kit::number::exact_u64;
use host_core::Handle;

use crate::abi::buffers::must;
use crate::abi::raw;
use crate::js::{self, Arg, Js, Outcome, Value};

const NAVIGATOR: &str = "navigator";
const STORAGE: &str = "storage";
const GET_DIRECTORY: &str = "getDirectory";
const IS_SECURE_CONTEXT: &str = "isSecureContext";
const DEDICATED_WORKER_SCOPE: &str = "DedicatedWorkerGlobalScope";
const GET_DIRECTORY_HANDLE: &str = "getDirectoryHandle";
const GET_FILE_HANDLE: &str = "getFileHandle";
const CREATE_SYNC_ACCESS_HANDLE: &str = "createSyncAccessHandle";
const REMOVE_ENTRY: &str = "removeEntry";
const KEYS: &str = "keys";
const CREATE: &str = "create";
const GET_SIZE: &str = "getSize";
const FLUSH: &str = "flush";
const CLOSE: &str = "close";
const LENGTH: &str = "length";
const ARRAY: &str = "Array";
const FROM_ASYNC: &str = "fromAsync";

fn storage() -> Outcome {
    js::global(NAVIGATOR).get(STORAGE)
}

#[must_use]
pub fn has_storage() -> bool {
    storage().is_ok_and(|storage| !storage.is_undefined() && storage.has(GET_DIRECTORY))
}

#[must_use]
pub fn is_secure() -> bool {
    let secure = js::GLOBAL.get(IS_SECURE_CONTEXT);
    secure.is_ok_and(|secure| secure.is_undefined() || secure.truthy())
}

#[must_use]
pub fn in_dedicated_worker() -> bool {
    js::GLOBAL.has(DEDICATED_WORKER_SCOPE) && js::GLOBAL.instance_of(DEDICATED_WORKER_SCOPE)
}

fn creating(create: bool) -> Value {
    let options = must(js::object());
    must(options.set(CREATE, create));
    options
}

pub fn start_root(tag: u32) {
    js::settle(storage().and_then(|storage| storage.call(GET_DIRECTORY, &[])), tag);
}

pub fn start_child(directory: Handle, name: &str, tag: u32) {
    let options = creating(true);
    js::settle(directory.call(GET_DIRECTORY_HANDLE, &[Arg::from(name), Arg::from(&options)]), tag);
}

pub fn start_names(directory: Handle, tag: u32) {
    let listed =
        directory.call(KEYS, &[]).and_then(|keys| js::global(ARRAY).call(FROM_ASYNC, &[Arg::from(&keys)]));
    js::settle(listed, tag);
}

pub fn start_file(directory: Handle, name: &str, create: bool, tag: u32) {
    let options = creating(create);
    js::settle(directory.call(GET_FILE_HANDLE, &[Arg::from(name), Arg::from(&options)]), tag);
}

pub fn start_sync(file: Handle, tag: u32) {
    js::settle(file.call(CREATE_SYNC_ACCESS_HANDLE, &[]), tag);
}

pub fn start_remove(directory: Handle, name: &str, tag: u32) {
    js::settle(directory.call(REMOVE_ENTRY, &[Arg::from(name)]), tag);
}

fn count_of(result: f64) -> Result<usize, Value> {
    if result < 0.0 {
        let handle = device_kit::number::exact_u32(-result).unwrap_or_default();
        return Err(Value::adopt(Handle::new(handle)));
    }
    Ok(exact_u64(result).and_then(|count| usize::try_from(count).ok()).unwrap_or_default())
}

pub fn file_read(
    file: Handle,
    buffer: Handle,
    offset: usize,
    length: usize,
    at: u64,
) -> Result<usize, Value> {
    count_of(raw::js_file_read(file.raw(), buffer.raw(), narrow(offset), narrow(length), js::wide(at)))
}

pub fn file_write(
    file: Handle,
    buffer: Handle,
    offset: usize,
    length: usize,
    at: u64,
) -> Result<usize, Value> {
    count_of(raw::js_file_write(file.raw(), buffer.raw(), narrow(offset), narrow(length), js::wide(at)))
}

fn narrow(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

pub fn file_size(file: Handle) -> Result<u64, Value> {
    let size = file.call(GET_SIZE, &[])?.number();
    Ok(exact_u64(size).unwrap_or_default())
}

pub fn file_flush(file: Handle) -> Result<(), Value> {
    file.call(FLUSH, &[]).map(drop)
}

pub fn file_close(file: Handle) -> Result<(), Value> {
    file.call(CLOSE, &[]).map(drop)
}

#[must_use]
pub fn name_count(names: Handle) -> usize {
    names
        .get(LENGTH)
        .ok()
        .and_then(|length| exact_u64(length.number()))
        .and_then(|count| usize::try_from(count).ok())
        .unwrap_or_default()
}

#[must_use]
pub fn name_at(names: Handle, index: usize) -> String {
    names.get_at(index).map_or_default(|name| name.text())
}
