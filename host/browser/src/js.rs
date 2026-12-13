use std::cell::RefCell;
use std::collections::HashMap;

use device_kit::number::exact_u64;
use host_core::Handle;

use crate::abi::raw;

pub const UNDEFINED: Handle = Handle::new(1);
pub const GLOBAL: Handle = Handle::new(2);
pub const HOST: Handle = Handle::new(3);
pub const OWN_MEMORY: Handle = Handle::new(4);
pub const LOADER_URL: Handle = Handle::new(5);
pub const ATTACHMENT: Handle = Handle::new(6);
pub const LOADER: Handle = Handle::new(7);

const PUSH: &str = "push";
const BUFFER: &str = "buffer";
const LENGTH: &str = "length";
const STRING: &str = "String";
const TEXT_ENCODER: &str = "TextEncoder";
const ENCODE: &str = "encode";
const UINT8_ARRAY: &str = "Uint8Array";

#[derive(Debug)]
pub struct Value(Handle);

pub type Outcome = Result<Value, Value>;

impl Value {
    #[must_use]
    pub const fn adopt(handle: Handle) -> Self {
        Self(handle)
    }

    #[must_use]
    pub fn into_handle(self) -> Handle {
        let handle = self.0;
        std::mem::forget(self);
        handle
    }
}

impl Drop for Value {
    fn drop(&mut self) {
        raw::js_release(self.0.raw());
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Arg<'a> {
    Handle(Handle),
    Number(f64),
    Text(&'a str),
    Truth(bool),
    Nothing,
}

impl From<Handle> for Arg<'_> {
    fn from(handle: Handle) -> Self {
        Self::Handle(handle)
    }
}

impl From<&Value> for Arg<'_> {
    fn from(value: &Value) -> Self {
        Self::Handle(value.0)
    }
}

impl From<f64> for Arg<'_> {
    fn from(number: f64) -> Self {
        Self::Number(number)
    }
}

impl From<u32> for Arg<'_> {
    fn from(number: u32) -> Self {
        Self::Number(f64::from(number))
    }
}

impl From<i32> for Arg<'_> {
    fn from(number: i32) -> Self {
        Self::Number(f64::from(number))
    }
}

impl From<usize> for Arg<'_> {
    fn from(number: usize) -> Self {
        Self::Number(wide(number as u64))
    }
}

impl From<u64> for Arg<'_> {
    fn from(number: u64) -> Self {
        Self::Number(wide(number))
    }
}

impl<'a> From<&'a str> for Arg<'a> {
    fn from(text: &'a str) -> Self {
        Self::Text(text)
    }
}

impl From<bool> for Arg<'_> {
    fn from(truth: bool) -> Self {
        Self::Truth(truth)
    }
}

#[must_use]
pub fn wide_signed(value: i64) -> f64 {
    #[expect(clippy::cast_precision_loss)]
    let wide = value as f64;
    wide
}

#[must_use]
pub fn wide(value: u64) -> f64 {
    #[expect(clippy::cast_precision_loss)]
    let wide = value as f64;
    wide
}

thread_local! {
    static KEYS: RefCell<HashMap<&'static str, Handle>> = RefCell::new(HashMap::new());
    static GLOBALS: RefCell<HashMap<&'static str, Handle>> = RefCell::new(HashMap::new());
}

fn outcome(result: i32) -> Outcome {
    let handle = Handle::new(result.unsigned_abs());
    if result < 0 { Err(Value(handle)) } else { Ok(Value(handle)) }
}

pub fn copy_bytes(
    target: Handle,
    target_offset: usize,
    source: Handle,
    source_offset: usize,
    length: usize,
) -> Result<(), Value> {
    let status = raw::js_copy(
        target.raw(),
        narrow(target_offset),
        source.raw(),
        narrow(source_offset),
        narrow(length),
    );
    if status < 0 { Err(Value(Handle::new(status.unsigned_abs()))) } else { Ok(()) }
}

fn flag(result: i32) -> Result<bool, Value> {
    if result < 0 { Err(Value(Handle::new(result.unsigned_abs()))) } else { Ok(result > 0) }
}

fn narrow(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn string_handle(text: &str) -> Handle {
    Handle::new(raw::js_string(narrow(text.as_ptr().addr()), narrow(text.len())))
}

#[must_use]
pub fn key(name: &'static str) -> Handle {
    KEYS.with_borrow_mut(|keys| *keys.entry(name).or_insert_with(|| string_handle(name)))
}

#[must_use]
pub fn global(name: &'static str) -> Handle {
    let cached = GLOBALS.with_borrow(|globals| globals.get(name).copied());
    cached.unwrap_or_else(|| {
        let found = GLOBAL.get(name).map_or(UNDEFINED, Value::into_handle);
        GLOBALS.with_borrow_mut(|globals| globals.insert(name, found));
        found
    })
}

#[must_use]
pub fn text(content: &str) -> Value {
    Value(string_handle(content))
}

#[must_use]
pub fn number(value: f64) -> Value {
    Value(Handle::new(raw::js_number(value)))
}

#[must_use]
pub fn int64(value: &Value) -> i64 {
    raw::js_i64(value.0.raw())
}

#[must_use]
pub fn bigint(value: i64) -> Value {
    Value(Handle::new(raw::js_bigint(value)))
}

#[must_use]
pub fn duplicate(handle: Handle) -> Handle {
    Handle::new(raw::js_dup(handle.raw()))
}

pub fn release(handle: Handle) {
    raw::js_release(handle.raw());
}

struct Prepared {
    handles: Vec<Handle>,
    temporaries: Vec<Value>,
}

fn prepare(arguments: &[Arg<'_>]) -> Prepared {
    let mut prepared = Prepared { handles: Vec::new(), temporaries: Vec::new() };
    for argument in arguments {
        let handle = match *argument {
            Arg::Handle(handle) => handle,
            Arg::Number(value) => hold(&mut prepared, number(value)),
            Arg::Text(content) => hold(&mut prepared, text(content)),
            Arg::Truth(truth) => hold(&mut prepared, number(f64::from(u8::from(truth)))),
            Arg::Nothing => UNDEFINED,
        };
        prepared.handles.push(handle);
    }
    prepared
}

fn hold(prepared: &mut Prepared, value: Value) -> Handle {
    let handle = value.0;
    prepared.temporaries.push(value);
    handle
}

#[must_use]
pub fn array_of(items: &[Handle]) -> Value {
    let raws: Vec<u32> = items.iter().map(|item| item.raw()).collect();
    let created = match raws.as_slice() {
        [] => raw::js_array0(),
        [first] => raw::js_array1(*first),
        [first, second] => raw::js_array2(*first, *second),
        [first, second, third] => raw::js_array3(*first, *second, *third),
        [first, second, third, fourth] => raw::js_array4(*first, *second, *third, *fourth),
        [first, second, third, fourth, fifth] => raw::js_array5(*first, *second, *third, *fourth, *fifth),
        [first, second, third, fourth, fifth, sixth, rest @ ..] => {
            let array = Value(Handle::new(raw::js_array6(*first, *second, *third, *fourth, *fifth, *sixth)));
            for more in rest {
                let _ = array.call(PUSH, &[Arg::Handle(Handle::new(*more))]);
            }
            return array;
        }
    };
    Value(Handle::new(created))
}

pub fn apply(function: Handle, this: Handle, arguments: &[Arg<'_>]) -> Outcome {
    let prepared = prepare(arguments);
    let list = array_of(&prepared.handles);
    outcome(raw::js_apply(function.raw(), this.raw(), list.0.raw()))
}

pub fn apply_array(function: Handle, this: Handle, arguments: &Value) -> Outcome {
    outcome(raw::js_apply(function.raw(), this.raw(), arguments.0.raw()))
}

pub fn construct(constructor: Handle, arguments: &[Arg<'_>]) -> Outcome {
    let prepared = prepare(arguments);
    let list = array_of(&prepared.handles);
    outcome(raw::js_construct(constructor.raw(), list.0.raw()))
}

pub fn construct_in(namespace: &'static str, class: &'static str, arguments: &[Arg<'_>]) -> Outcome {
    let constructor = global(namespace).get(class)?;
    construct(constructor.handle(), arguments)
}

pub fn construct_fresh(name: &'static str, arguments: &[Arg<'_>]) -> Outcome {
    let constructor = GLOBAL.get(name)?;
    construct(constructor.0, arguments)
}

pub fn construct_global(name: &'static str, arguments: &[Arg<'_>]) -> Outcome {
    construct(global(name), arguments)
}

pub fn object() -> Outcome {
    construct_global("Object", &[])
}

#[must_use]
pub fn callback(tag: u32, failed: bool, extra: u32) -> Value {
    Value(Handle::new(raw::js_callback(tag, u32::from(failed), extra)))
}

pub fn then(promise: Handle, tag: u32) -> Result<(), Value> {
    let succeeded = callback(tag, false, 0);
    let failed = callback(tag, true, 0);
    promise.call("then", &[Arg::from(&succeeded), Arg::from(&failed)]).map(drop)
}

pub fn then_pair(promise: &Value, succeeded: &Value, failed: &Value) -> Outcome {
    promise.call("then", &[Arg::from(succeeded), Arg::from(failed)])
}

pub fn then_only(promise: Handle, callback: &Value) -> Outcome {
    promise.call("then", &[Arg::from(callback)])
}

pub fn settle(promise: Outcome, tag: u32) {
    let outcome = promise.and_then(|promise| then(promise.0, tag));
    if let Err(error) = outcome {
        let rejected = global("Promise").call("reject", &[Arg::from(&error)]);
        if let Ok(rejected) = rejected {
            let _ = then(rejected.0, tag);
        }
    }
}

pub trait Js {
    fn handle(&self) -> Handle;

    fn get(&self, name: &'static str) -> Outcome {
        outcome(raw::js_get(self.handle().raw(), key(name).raw()))
    }

    fn get_text(&self, name: &str) -> Outcome {
        let property = text(name);
        outcome(raw::js_get(self.handle().raw(), property.0.raw()))
    }

    fn get_at(&self, index: usize) -> Outcome {
        let position = number(wide(index as u64));
        outcome(raw::js_get(self.handle().raw(), position.0.raw()))
    }

    fn set_text(&self, name: &str, value: &Value) -> Result<(), Value> {
        let property = text(name);
        flag(raw::js_set(self.handle().raw(), property.0.raw(), value.0.raw())).map(drop)
    }

    fn set<'a>(&self, name: &'static str, value: impl Into<Arg<'a>>) -> Result<(), Value> {
        let prepared = prepare(&[value.into()]);
        let assigned = raw::js_set(self.handle().raw(), key(name).raw(), prepared.handles[0].raw());
        flag(assigned).map(drop)
    }

    fn has(&self, name: &'static str) -> bool {
        flag(raw::js_has(self.handle().raw(), key(name).raw())).unwrap_or(false)
    }

    fn call(&self, method: &'static str, arguments: &[Arg<'_>]) -> Outcome {
        let function = self.get(method)?;
        apply(function.0, self.handle(), arguments)
    }

    fn number(&self) -> f64 {
        raw::js_f64(self.handle().raw())
    }

    fn truthy(&self) -> bool {
        raw::js_truthy(self.handle().raw()) != 0
    }

    fn is_undefined(&self) -> bool {
        raw::js_is_undefined(self.handle().raw()) != 0
    }

    fn is(&self, other: Handle) -> bool {
        raw::js_same(self.handle().raw(), other.raw()) != 0
    }

    fn instance_of(&self, constructor: &'static str) -> bool {
        let prototype = global(constructor).get("prototype");
        let tested =
            prototype.and_then(|prototype| prototype.call("isPrototypeOf", &[Arg::Handle(self.handle())]));
        tested.is_ok_and(|answer| answer.truthy())
    }

    fn text(&self) -> String {
        let converted = apply(global(STRING), UNDEFINED, &[Arg::Handle(self.handle())]);
        converted.map_or_else(|_| String::new(), |string| read_string(string.0))
    }
}

impl Js for Handle {
    fn handle(&self) -> Handle {
        *self
    }
}

impl Js for Value {
    fn handle(&self) -> Handle {
        self.0
    }
}

pub fn view_of(buffer: Handle, offset: usize, length: usize) -> Outcome {
    let source = buffer_of(buffer)?;
    construct_global(UINT8_ARRAY, &[Arg::from(&source), Arg::from(offset), Arg::from(length)])
}

pub fn buffer_of(object: Handle) -> Outcome {
    let inner = object.get(BUFFER)?;
    if inner.is_undefined() { Ok(Value(duplicate(object))) } else { Ok(inner) }
}

pub fn own_view(address: usize, length: usize) -> Outcome {
    view_of(OWN_MEMORY, address, length)
}

#[must_use]
pub fn byte_length(buffer: Handle) -> u64 {
    let length =
        buffer_of(buffer).and_then(|source| source.get("byteLength")).map_or(0.0, |value| value.number());
    exact_u64(length).unwrap_or_default()
}

fn read_string(string: Handle) -> String {
    let Ok(encoded) =
        construct_global(TEXT_ENCODER, &[]).and_then(|encoder| encoder.call(ENCODE, &[Arg::Handle(string)]))
    else {
        return String::new();
    };
    let count = encoded.get(LENGTH).map_or(0.0, |length| length.number());
    let length = exact_u64(count).and_then(|count| usize::try_from(count).ok()).unwrap_or_default();
    let mut bytes = vec![0_u8; length];
    if length > 0 {
        crate::abi::copy_to_memory(OWN_MEMORY, &mut bytes, encoded.0, 0);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[must_use]
pub fn is_object(candidate: Handle) -> bool {
    let wrapped = apply(global("Object"), UNDEFINED, &[Arg::Handle(candidate)]);
    wrapped.is_ok_and(|object| object.is(candidate))
}
