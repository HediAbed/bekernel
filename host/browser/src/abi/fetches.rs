use std::cell::{Cell, RefCell};
use std::rc::Rc;

use host_core::Handle;

use crate::abi::buffers::must;
use crate::js::{self, Arg, Js, Value};
use crate::reactor::{self, Event};

const FETCH: &str = "fetch";
const CACHE: &str = "cache";
const NO_CACHE: &str = "no-cache";
const STATUS_TEXT: &str = "statusText";
const URL: &str = "url";
const BODY: &str = "body";
const GET_READER: &str = "getReader";
const READ: &str = "read";
const DONE: &str = "done";
const VALUE: &str = "value";
const LENGTH: &str = "length";
const BYTE_LENGTH: &str = "byteLength";
const CLOSE: &str = "close";
const ENQUEUE: &str = "enqueue";
const ERROR: &str = "error";
const CANCEL: &str = "cancel";
const PULL: &str = "pull";
const RESPONSE: &str = "Response";
const READABLE_STREAM: &str = "ReadableStream";
const ARRAY_BUFFER: &str = "arrayBuffer";
const WEB_ASSEMBLY: &str = "WebAssembly";
const COMPILE_STREAMING: &str = "compileStreaming";
const STATUS: &str = "status";
const HEADERS: &str = "headers";
const CONTENT_TYPE: &str = "content-type";
const WASM_TYPE: &str = "application/wasm";
const FAILED_READ: u32 = 0;
const FAILED_COMPILE: u32 = 1;
const TAG_COUNT: usize = 4;
const PULL_TAG: usize = 0;
const CHUNK_TAG: usize = 1;
const FAILURE_TAG: usize = 2;
const CANCEL_TAG: usize = 3;

#[derive(Debug)]
struct Counted {
    reader: Value,
    controller: RefCell<Option<Value>>,
    loaded: Cell<u32>,
    failure: RefCell<Option<Value>>,
    progress: u32,
    tags: Cell<[u32; TAG_COUNT]>,
}

impl Counted {
    fn pulled(&self, controller: Handle) {
        *self.controller.borrow_mut() = Some(Value::adopt(js::duplicate(controller)));
        let chunk = js::callback(self.tags.get()[CHUNK_TAG], false, 0);
        let error = js::callback(self.tags.get()[FAILURE_TAG], true, 0);
        let pending = must(self.reader.call(READ, &[]).and_then(|read| js::then_pair(&read, &chunk, &error)));
        reactor::answer(pending);
    }

    fn chunk(&self, result: Handle) {
        let controller = self.controller.borrow();
        let Some(controller) = controller.as_ref() else { return };
        if must(result.get(DONE)).truthy() {
            must(controller.call(CLOSE, &[]));
            self.finish();
            return;
        }
        let value = must(result.get(VALUE));
        let received = device_kit::number::exact_u32(must(value.get(LENGTH)).number()).unwrap_or_default();
        self.loaded.set(self.loaded.get() + received);
        reactor::dispatch(self.progress, &Event::new(false, self.loaded.get(), js::UNDEFINED));
        must(controller.call(ENQUEUE, &[Arg::from(&value)]));
    }

    fn failed(&self, error: Handle) {
        *self.failure.borrow_mut() = Some(Value::adopt(js::duplicate(error)));
        if let Some(controller) = self.controller.borrow().as_ref() {
            must(controller.call(ERROR, &[Arg::Handle(error)]));
        }
        self.finish();
    }

    fn cancelled(&self, reason: Handle) {
        let cancelling = must(self.reader.call(CANCEL, &[Arg::Handle(reason)]));
        reactor::answer(cancelling);
        self.finish();
    }

    fn finish(&self) {
        for tag in self.tags.get() {
            reactor::unsubscribe(tag);
        }
    }
}

fn counted(response: Handle, progress: u32) -> Result<(Value, Rc<Counted>), Value> {
    let reader = response.get(BODY)?.call(GET_READER, &[])?;
    let state = Rc::new(Counted {
        reader,
        controller: RefCell::new(None),
        loaded: Cell::new(0),
        failure: RefCell::new(None),
        progress,
        tags: Cell::new([0; TAG_COUNT]),
    });
    let on_state = |action: fn(&Counted, Handle)| {
        let state = Rc::clone(&state);
        reactor::on(move |event| action(&state, event.value()))
    };
    let tags = [
        on_state(Counted::pulled),
        on_state(Counted::chunk),
        on_state(Counted::failed),
        on_state(Counted::cancelled),
    ];
    state.tags.set(tags);
    let source = js::object()?;
    source.set(PULL, &js::callback(tags[PULL_TAG], false, 0))?;
    source.set(CANCEL, &js::callback(tags[CANCEL_TAG], false, 0))?;
    let stream = js::construct_global(READABLE_STREAM, &[Arg::from(&source)])?;
    Ok((stream, state))
}

pub fn start_get(url: &str, tag: u32) {
    let options = must(js::object());
    must(options.set(CACHE, NO_CACHE));
    js::settle(js::GLOBAL.call(FETCH, &[Arg::from(url), Arg::from(&options)]), tag);
}

#[must_use]
pub fn status_text_of(response: Handle) -> String {
    response.get(STATUS_TEXT).map_or_default(|text| text.text())
}

#[must_use]
pub fn url_of(response: Handle) -> String {
    response.get(URL).map_or_default(|url| url.text())
}

fn failure_or(counted: Option<&Rc<Counted>>, error: Handle) -> Value {
    let read = counted.and_then(|counted| counted.failure.borrow_mut().take());
    read.unwrap_or_else(|| Value::adopt(js::duplicate(error)))
}

pub fn start_collect(response: Handle, tag: u32, progress: u32) {
    let body = response.get(BODY).ok().filter(|body| !body.is_undefined());
    let source = body.map(|_| counted(response, progress));
    let (stream, state) = match source {
        Some(Ok((stream, state))) => (Some(stream), Some(state)),
        Some(Err(error)) => {
            reactor::dispatch(tag, &Event::new(true, 0, error.handle()));
            return;
        }
        None => (None, None),
    };
    let finished = reactor::once(move |event| {
        if event.failed {
            let error = failure_or(state.as_ref(), event.value());
            reactor::dispatch(tag, &Event::new(true, 0, error.handle()));
            return;
        }
        let length = event.value().get(BYTE_LENGTH).map_or(0.0, |length| length.number());
        reactor::dispatch(
            tag,
            &Event::new(false, device_kit::number::exact_u32(length).unwrap_or_default(), event.value()),
        );
    });
    let collected = js::construct_global(RESPONSE, &[stream.as_ref().map_or(Arg::Nothing, Arg::from)])
        .and_then(|collecting| collecting.call(ARRAY_BUFFER, &[]));
    js::settle(collected, finished);
}

pub fn start_compile_stream(response: Handle, tag: u32, progress: u32) {
    let (stream, state) = match counted(response, progress) {
        Ok(counted) => counted,
        Err(error) => {
            reactor::dispatch(tag, &Event::new(true, FAILED_READ, error.handle()));
            return;
        }
    };
    let finished = reactor::once(move |event| {
        if event.failed {
            let read = state.failure.borrow_mut().take();
            let failed_in = if read.is_some() { FAILED_READ } else { FAILED_COMPILE };
            let error = read.unwrap_or_else(|| Value::adopt(js::duplicate(event.value())));
            reactor::dispatch(tag, &Event::new(true, failed_in, error.handle()));
            return;
        }
        reactor::dispatch(tag, &Event::new(false, 0, event.value()));
    });
    let compiled = wasm_response(response, &stream)
        .and_then(|wrapped| js::global(WEB_ASSEMBLY).call(COMPILE_STREAMING, &[Arg::from(&wrapped)]));
    js::settle(compiled, finished);
}

fn wasm_response(source: Handle, stream: &Value) -> js::Outcome {
    let headers = js::object()?;
    headers.set(CONTENT_TYPE, WASM_TYPE)?;
    let init = js::object()?;
    init.set(STATUS, &source.get(STATUS)?)?;
    init.set(HEADERS, &headers)?;
    js::construct_global(RESPONSE, &[Arg::from(stream), Arg::from(&init)])
}
