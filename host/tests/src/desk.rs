use std::cell::{Cell, RefCell};
use std::rc::Rc;

use device_kit::number::exact_u32;
use host_browser::abi;
use host_browser::js::{self, Arg, Js, OWN_MEMORY, UNDEFINED, Value};
use host_browser::{BrowserControl, Handle, answer, on, once, request};
use host_core::{
    BootSpec, ControlMemory, ControlWord, EVENT_CAPACITY, ExitInfo, ExitKind, FromWorker, NO_OBJECT,
    ToWorker, Wire,
};

use crate::harness::{Run, Verdict, ensure};

const POLL_MS: f64 = 5.0;
const WAIT_MS: f64 = 8000.0;
const NO_TOKEN: u32 = 0;
const DOCUMENT: &str = "document";
const NAVIGATOR: &str = "navigator";
const CREATE_ELEMENT: &str = "createElement";
const APPEND: &str = "append";
const BODY: &str = "body";
const REMOVE: &str = "remove";
const QUERY: &str = "querySelector";
const BY_ID: &str = "getElementById";
const WORKER: &str = "Worker";
const FETCH: &str = "fetch";
const KERNEL_FILE: &str = "bekernel.wasm";
const LAYERS_FILE: &str = "layers.json";
const KERNEL_BYTES: usize = 4096;
const SHA256_DIGITS: usize = 64;
const LOCK: &str = "bekernel:data-disk";
const CANVAS_STYLE: &str = "position: fixed; left: 0; top: 0; width: 80px; height: 40px";
const ELEMENTS: [(&str, &str); 6] = [
    ("section", "boot"),
    ("p", "boot-message"),
    ("progress", "boot-progress"),
    ("ul", "boot-details"),
    ("button", "boot-action"),
    ("canvas", "display"),
];
const AUDIO_CONTEXT: &str = "AudioContext";
const SAMPLE_RATE: &str = "sampleRate";
const PICTURE_EMPTY: &str = "the picture has no pixel";
const PIXEL_BYTES: usize = 4;

type Posted = Rc<RefCell<Vec<Result<ToWorker, String>>>>;

pub fn js_failed<T>(outcome: Result<T, Value>) -> Result<T, String> {
    outcome.map_err(|error| error.text())
}

pub async fn pause(milliseconds: f64) {
    let (tag, elapsed) = request(|_| ());
    let _timer = abi::start_timer(milliseconds, tag, NO_TOKEN);
    elapsed.await;
}

pub async fn until(what: &str, mut holds: impl FnMut() -> bool) -> Verdict {
    let mut waited = 0.0;
    while !holds() {
        ensure(waited < WAIT_MS, || format!("timed out waiting for {what}"))?;
        pause(POLL_MS).await;
        waited += POLL_MS;
    }
    Ok(())
}

#[derive(Debug, Default)]
struct Fake {
    object: RefCell<Option<Value>>,
    terminated: Cell<bool>,
    ports: RefCell<Vec<Value>>,
}

impl Fake {
    fn target(&self) -> Option<Handle> {
        self.object.borrow().as_ref().map(Js::handle)
    }
}

pub struct Frames {
    buffer: Handle,
    capacity: usize,
}

impl Frames {
    pub fn publish(&self, slot: usize, sequence: i32, width: i32, height: i32, pixel: [u8; PIXEL_BYTES]) {
        const HEADER_BYTES: usize = 64;
        const SLOT_WORD: usize = 4;
        const SLOT_WORDS: usize = 4;
        const FRESH: i32 = 4;
        let at = SLOT_WORD + slot * SLOT_WORDS;
        let pixels: Vec<u8> = pixel.iter().copied().cycle().take(self.capacity).collect();
        abi::copy_from_memory(self.buffer, HEADER_BYTES + slot * self.capacity, OWN_MEMORY, &pixels);
        abi::store(self.buffer, at, width);
        abi::store(self.buffer, at + 1, height);
        abi::store(self.buffer, at + 2, sequence);
        abi::store(self.buffer, 0, i32::try_from(slot).unwrap_or_default() | FRESH);
    }
}

pub struct Desk {
    root: Value,
    canvas: Value,
    fake: Rc<Fake>,
    posted: Posted,
    real_worker: Value,
    real_fetch: Value,
}

fn document() -> Handle {
    js::global(DOCUMENT)
}

pub fn element(id: &'static str) -> Result<Value, String> {
    js_failed(document().call(BY_ID, &[Arg::from(id)]))
}

pub fn text_of(id: &'static str) -> Result<String, String> {
    Ok(js_failed(element(id)?.get("textContent"))?.text())
}

pub fn is_hidden(id: &'static str) -> Result<bool, String> {
    Ok(js_failed(element(id)?.get("hidden"))?.truthy())
}

fn element_of(tag: &'static str, id: &'static str) -> Result<Value, String> {
    let element = js_failed(document().call(CREATE_ELEMENT, &[Arg::from(tag)]))?;
    js_failed(element.set("id", id))?;
    Ok(element)
}

fn mount() -> Result<(Value, Value), String> {
    let root = js_failed(document().call(CREATE_ELEMENT, &[Arg::from("div")]))?;
    for (tag, id) in ELEMENTS {
        js_failed(root.call(APPEND, &[Arg::from(&element_of(tag, id)?)]))?;
    }
    let canvas = js_failed(root.call(QUERY, &[Arg::from("canvas")]))?;
    js_failed(canvas.set("tabIndex", 0.0))?;
    js_failed(js_failed(canvas.get("style"))?.set("cssText", CANVAS_STYLE))?;
    let body = js_failed(document().get(BODY))?;
    js_failed(body.call(APPEND, &[Arg::from(&root)]))?;
    Ok((root, canvas))
}

fn record_post(posted: &Posted, message: Handle) {
    let Some(record) = abi::event_data(message) else { return };
    let record = record.handle();
    let wire = Wire {
        kind: abi::message_kind_of(record),
        bytes: abi::message_bytes(record),
        objects: std::array::from_fn(|index| abi::message_object_at(record, index)),
        transfer: 0,
    };
    posted.borrow_mut().push(ToWorker::decode(&wire).map_err(|error| error.to_string()));
}

fn bound_method(object: &Value, method: &'static str) -> Result<Value, String> {
    let function = js_failed(object.get(method))?;
    let bind = js_failed(js_failed(js::global("Function").get("prototype"))?.get("bind"))?;
    js_failed(js::apply(bind.handle(), function.handle(), &[Arg::from(object)]))
}

fn fake_worker(fake: &Rc<Fake>, posted: &Posted) -> Result<Value, String> {
    let object = js_failed(js::construct_global("EventTarget", &[]))?;
    let channel = js_failed(js::construct_global("MessageChannel", &[]))?;
    let (outbox, inbox) = (js_failed(channel.get("port1"))?, js_failed(channel.get("port2"))?);
    let post_tag = {
        let posted = Rc::clone(posted);
        on(move |event| record_post(&posted, event.value()))
    };
    js_failed(inbox.set("onmessage", &js::callback(post_tag, false, 0)))?;
    let terminate_tag = {
        let fake = Rc::clone(fake);
        on(move |_| fake.terminated.set(true))
    };
    js_failed(object.set("postMessage", &bound_method(&outbox, "postMessage")?))?;
    js_failed(object.set("terminate", &js::callback(terminate_tag, false, 0)))?;
    fake.ports.borrow_mut().extend([outbox, inbox]);
    Ok(object)
}

fn proxy_constructing(real: &Value, tag: u32) -> Result<Value, String> {
    let handler = js_failed(js::object())?;
    js_failed(handler.set("construct", &js::callback(tag, false, 0)))?;
    js_failed(js::construct_global("Proxy", &[Arg::from(real), Arg::from(&handler)]))
}

fn install_worker(fake: &Rc<Fake>, posted: &Posted) -> Result<Value, String> {
    let real = js_failed(js::GLOBAL.get(WORKER))?;
    let (fake, posted) = (Rc::clone(fake), Rc::clone(posted));
    let tag = on(move |_| {
        if let Ok(object) = fake_worker(&fake, &posted) {
            let handle = object.handle();
            *fake.object.borrow_mut() = Some(object);
            answer(Value::adopt(js::duplicate(handle)));
        }
    });
    js_failed(js::GLOBAL.set(WORKER, &proxy_constructing(&real, tag)?))?;
    Ok(real)
}

fn manifest() -> String {
    let digest = "0".repeat(SHA256_DIGITS);
    format!(
        r#"{{"layers":[{{"name":"base","id":"base-1","file":"base.erofs","size":{KERNEL_BYTES},"sha256":"{digest}"}}]}}"#
    )
}

fn kernel_response() -> Result<Value, String> {
    let body = js_failed(js::construct_global("Uint8Array", &[Arg::from(KERNEL_BYTES)]))?;
    let headers = js_failed(js::object())?;
    js_failed(headers.set_text("content-length", &js::text(&KERNEL_BYTES.to_string())))?;
    let init = js_failed(js::object())?;
    js_failed(init.set("headers", &headers))?;
    js_failed(js::construct_global("Response", &[Arg::from(&body), Arg::from(&init)]))
}

fn answered_fetch(url: &str, real: Handle) -> Result<Value, String> {
    if url.ends_with(KERNEL_FILE) {
        resolved(&kernel_response()?)
    } else if url.ends_with(LAYERS_FILE) {
        resolved(&js_failed(js::construct_global("Response", &[Arg::from(manifest().as_str())]))?)
    } else {
        js_failed(js::apply(real, js::GLOBAL, &[Arg::from(url)]))
    }
}

fn resolved(value: &Value) -> Result<Value, String> {
    js_failed(js::global("Promise").call("resolve", &[Arg::from(value)]))
}

fn install_fetch() -> Result<Value, String> {
    let real = js_failed(js::GLOBAL.get(FETCH))?;
    let real_handle = js::duplicate(real.handle());
    let tag = on(move |event| {
        if let Ok(promise) = answered_fetch(&event.value().text(), real_handle) {
            answer(promise);
        }
    });
    js_failed(js::GLOBAL.set(FETCH, &js::callback(tag, false, 0)))?;
    Ok(real)
}

pub fn init(numbers: &[(&'static str, f64)], texts: &[(&'static str, &str)]) -> Result<Value, String> {
    let options = js_failed(js::object())?;
    js_failed(options.set("bubbles", true))?;
    js_failed(options.set("cancelable", true))?;
    for (name, number) in numbers {
        js_failed(options.set(name, *number))?;
    }
    for (name, text) in texts {
        js_failed(options.set(name, *text))?;
    }
    Ok(options)
}

pub fn fire(
    target: &impl Js,
    class: &'static str,
    kind: &str,
    numbers: &[(&'static str, f64)],
    texts: &[(&'static str, &str)],
) -> Result<bool, String> {
    let options = init(numbers, texts)?;
    let event = js_failed(js::construct_global(class, &[Arg::from(kind), Arg::from(&options)]))?;
    js_failed(target.call("dispatchEvent", &[Arg::from(&event)]))?;
    Ok(js_failed(event.get("defaultPrevented"))?.truthy())
}

pub fn key(kind: &str, code: &str, numbers: &[(&'static str, f64)]) -> Result<bool, String> {
    fire(&js::GLOBAL, "KeyboardEvent", kind, numbers, &[("code", code)])
}

impl Desk {
    pub fn boot_spec(&self) -> Option<BootSpec> {
        self.posted.borrow().iter().rev().find_map(|message| match message {
            Ok(ToWorker::Boot(spec)) => Some((**spec).clone()),
            _ => None,
        })
    }

    pub fn messages(&self) -> Vec<ToWorker> {
        self.posted.borrow().iter().filter_map(|message| message.as_ref().ok().cloned()).collect()
    }

    pub fn count(&self, wanted: &ToWorker) -> usize {
        self.messages().iter().filter(|message| *message == wanted).count()
    }

    pub fn clipboard_posts(&self) -> Vec<(u32, String)> {
        self.messages()
            .into_iter()
            .filter_map(|message| match message {
                ToWorker::Clipboard { id, text } => Some((id, text)),
                _ => None,
            })
            .collect()
    }

    pub fn display_sizes(&self) -> Vec<ToWorker> {
        self.messages()
            .into_iter()
            .filter(|message| matches!(message, ToWorker::DisplaySize { .. }))
            .collect()
    }

    pub fn undecodable(&self) -> Vec<String> {
        self.posted.borrow().iter().filter_map(|message| message.as_ref().err().cloned()).collect()
    }

    pub fn posted_count(&self) -> usize {
        self.posted.borrow().len()
    }

    pub const fn canvas(&self) -> &Value {
        &self.canvas
    }

    pub fn terminated(&self) -> bool {
        self.fake.terminated.get()
    }

    pub fn deliver(&self, message: &FromWorker) -> Result<(), String> {
        let wire = message.encode();
        let bytes = js_failed(js::construct_global("ArrayBuffer", &[Arg::from(wire.bytes.len())]))?;
        if !wire.bytes.is_empty() {
            abi::copy_from_memory(bytes.handle(), 0, OWN_MEMORY, &wire.bytes);
        }
        let objects =
            wire.objects.map(|handle| if handle.raw() == NO_OBJECT.raw() { UNDEFINED } else { handle });
        let data = js_failed(js::object())?;
        js_failed(data.set("kind", wire.kind))?;
        js_failed(data.set("bytes", &bytes))?;
        js_failed(data.set("objects", &js::array_of(&objects)))?;
        let event = js_failed(js::construct_global("Event", &[Arg::from("message")]))?;
        js_failed(event.set("data", &data))?;
        let target = self.fake.target().ok_or("the page has not started its worker")?;
        js_failed(target.call("dispatchEvent", &[Arg::from(&event)])).map(drop)
    }

    pub async fn booted(&self) -> Result<BootSpec, String> {
        self.deliver(&FromWorker::Ready)?;
        until("the boot message", || self.boot_spec().is_some()).await?;
        self.boot_spec().ok_or_else(|| "the boot message vanished".to_owned())
    }

    pub fn control(&self) -> Result<BrowserControl, String> {
        let spec = self.boot_spec().ok_or("the worker was not booted")?;
        Ok(BrowserControl::new(spec.shared, OWN_MEMORY))
    }

    pub fn word(&self, word: ControlWord) -> Result<i32, String> {
        Ok(self.control()?.load(word))
    }

    pub fn mark_idle(&self) -> Result<(), String> {
        const IDLE_WAITING: i32 = 1;
        self.control()?.store(ControlWord::Idle, IDLE_WAITING);
        Ok(())
    }

    pub fn events_written(&self) -> Result<Vec<[f64; 3]>, String> {
        let control = self.control()?;
        let head = control.load(ControlWord::EventHead);
        let tail = control.load(ControlWord::EventTail);
        let count = head.wrapping_sub(tail).max(0);
        Ok((0..count)
            .map(|index| {
                let position = tail.wrapping_add(index).cast_unsigned() as usize;
                let mut words = [0.0; 3];
                control.read_events(position & (EVENT_CAPACITY - 1), &mut words);
                words
            })
            .collect())
    }

    pub fn frames(&self, width: u32, height: u32) -> Result<Frames, String> {
        const HEADER_BYTES: usize = 64;
        const SLOTS: usize = 3;
        let capacity = usize::try_from(width * height).unwrap_or_default() * PIXEL_BYTES;
        let buffer = abi::new_shared_buffer(HEADER_BYTES + SLOTS * capacity);
        self.deliver(&FromWorker::FrameBuffer {
            buffer,
            capacity: u64::try_from(capacity).unwrap_or_default(),
        })?;
        Ok(Frames { buffer, capacity })
    }

    pub fn canvas_pixel(&self) -> Result<[u8; PIXEL_BYTES], String> {
        let context = js_failed(self.canvas.call("getContext", &[Arg::from("2d")]))?;
        let area = [Arg::Number(0.0), Arg::Number(0.0), Arg::Number(1.0), Arg::Number(1.0)];
        let image = js_failed(context.call("getImageData", &area))?;
        let data = js_failed(image.get("data"))?;
        let mut pixel = [0; PIXEL_BYTES];
        for (index, byte) in pixel.iter_mut().enumerate() {
            let value = js_failed(data.get_at(index))?.number();
            *byte = exact_u32(value).and_then(|byte| u8::try_from(byte).ok()).ok_or(PICTURE_EMPTY)?;
        }
        Ok(pixel)
    }

    pub fn is_focused(&self) -> bool {
        document().get("activeElement").is_ok_and(|active| active.is(self.canvas.handle()))
    }

    pub fn pointer_is_hidden(&self) -> bool {
        let classes = js_failed(self.canvas.get("classList"));
        classes
            .and_then(|classes| js_failed(classes.call("contains", &[Arg::from("pointer-hidden")])))
            .is_ok_and(|hidden| hidden.truthy())
    }

    pub async fn shown(&self, width: u32, height: u32, pixel: [u8; PIXEL_BYTES]) -> Result<Frames, String> {
        self.booted().await?;
        self.deliver(&FromWorker::Started { memory_mib: 1 })?;
        self.deliver(&FromWorker::Display(Some(host_core::DisplayMode { width, height })))?;
        let frames = self.frames(width, height)?;
        let (wide, high) =
            (i32::try_from(width).unwrap_or_default(), i32::try_from(height).unwrap_or_default());
        frames.publish(2, 1, wide, high, pixel);
        Ok(frames)
    }

    pub async fn close(self) -> Verdict {
        let exit = ExitInfo { code: 0, reason: "halt".to_owned(), kind: ExitKind::Halt };
        self.deliver(&FromWorker::Exit(exit))?;
        until("the worker to be terminated", || self.terminated()).await?;
        until_lock_is_free().await?;
        js_failed(self.root.call(REMOVE, &[]))?;
        js_failed(js::GLOBAL.set(WORKER, &self.real_worker))?;
        js_failed(js::GLOBAL.set(FETCH, &self.real_fetch))?;
        ensure(self.undecodable().is_empty(), || format!("the page posted {:?}", self.undecodable()))
    }
}

async fn lock_is_free() -> Result<bool, String> {
    let held = once(|event| answer(js::number(if event.value().truthy() { 1.0 } else { 0.0 })));
    let options = js_failed(js::object())?;
    js_failed(options.set("ifAvailable", true))?;
    let locks = js_failed(js::global(NAVIGATOR).get("locks"))?;
    let callback = js::callback(held, false, 0);
    let args = [Arg::from(LOCK), Arg::from(&options), Arg::from(&callback)];
    let promise = js_failed(locks.call("request", &args))?;
    let (tag, outcome) = request(|event| event.value().truthy());
    js_failed(js::then(promise.handle(), tag))?;
    Ok(outcome.await)
}

async fn until_lock_is_free() -> Verdict {
    let mut waited = 0.0;
    while !lock_is_free().await? {
        ensure(waited < WAIT_MS, || "timed out waiting for the data disk lock to be free".to_owned())?;
        pause(POLL_MS).await;
        waited += POLL_MS;
    }
    Ok(())
}

pub async fn open() -> Result<Desk, String> {
    host_page::platform().attach_own(OWN_MEMORY);
    let (root, canvas) = mount()?;
    let fake = Rc::new(Fake::default());
    let posted: Posted = Rc::default();
    let real_worker = install_worker(&fake, &posted)?;
    let real_fetch = install_fetch()?;
    audio_spy()?;
    host_page::start();
    let desk = Desk { root, canvas, fake, posted, real_worker, real_fetch };
    until("the kernel worker", || desk.fake.target().is_some()).await?;
    Ok(desk)
}

pub fn with_desk<F>(body: F) -> Run
where
    F: AsyncFnOnce(&Desk) -> Verdict + 'static,
{
    Box::pin(async move {
        let desk = open().await?;
        let verdict = body(&desk).await;
        let closed = desk.close().await;
        verdict.and(closed)
    })
}

thread_local! {
    static AUDIO_RATES: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
    static AUDIO_SPIED: Cell<bool> = const { Cell::new(false) };
}

pub fn audio_rates() -> Vec<f64> {
    AUDIO_RATES.with_borrow(Clone::clone)
}

pub fn forget_audio() {
    AUDIO_RATES.with_borrow_mut(Vec::clear);
}

fn spy_trap(native: Handle) -> Result<Value, String> {
    let tag = on(move |event| {
        let arguments = event.value();
        let options = arguments.get_at(0);
        let rate = options
            .as_ref()
            .ok()
            .and_then(|options| options.get(SAMPLE_RATE).ok())
            .map_or(0.0, |rate| rate.number());
        AUDIO_RATES.with_borrow_mut(|rates| rates.push(rate));
        let forwarded = options.map(|options| js::construct(native, &[Arg::from(&options)]));
        if let Ok(Ok(context)) = forwarded {
            answer(context);
        }
    });
    let prototype = js_failed(js::global("Function").get("prototype"))?;
    let call = js_failed(prototype.get("call"))?;
    let bind = js_failed(prototype.get("bind"))?;
    let callback = js::callback(tag, false, 0);
    js_failed(js::apply(bind.handle(), call.handle(), &[Arg::from(&callback)]))
}

fn audio_spy() -> Result<(), String> {
    if AUDIO_SPIED.replace(true) || !js::GLOBAL.has(AUDIO_CONTEXT) {
        return Ok(());
    }
    let native = js_failed(js::GLOBAL.get(AUDIO_CONTEXT))?;
    let handler = js_failed(js::object())?;
    js_failed(handler.set("construct", &spy_trap(js::duplicate(native.handle()))?))?;
    let proxy = js_failed(js::construct_global("Proxy", &[Arg::from(&native), Arg::from(&handler)]))?;
    js_failed(js::GLOBAL.set(AUDIO_CONTEXT, &proxy))
}
