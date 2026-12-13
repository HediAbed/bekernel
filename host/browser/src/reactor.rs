use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use host_core::{Completion, Executor, Feed, Handle, Stream, oneshot, stream};

use crate::abi::raw;
use crate::js::{self, Js, Value};

const PREVENT_DEFAULT: &str = "preventDefault";
const NO_ANSWER: u32 = 0;

#[derive(Debug, Clone, Copy)]
pub struct Event {
    pub failed: bool,
    pub extra: u32,
    value: Handle,
}

impl Event {
    #[must_use]
    pub const fn new(failed: bool, extra: u32, value: Handle) -> Self {
        Self { failed, extra, value }
    }

    #[must_use]
    pub const fn value(&self) -> Handle {
        self.value
    }

    #[must_use]
    pub fn keep(&self) -> Handle {
        js::duplicate(self.value)
    }
}

type Once = Box<dyn FnOnce(Event)>;
type Repeating = Rc<dyn Fn(Event) -> bool>;

#[derive(Default)]
struct Reactor {
    next: Cell<u32>,
    once: RefCell<HashMap<u32, Once>>,
    repeating: RefCell<HashMap<u32, Repeating>>,
    executor: Executor,
}

thread_local! {
    static REACTOR: Reactor = Reactor::default();
    static PREVENT: Cell<bool> = const { Cell::new(false) };
    static ANSWER: RefCell<Option<Value>> = const { RefCell::new(None) };
    static NOOP: Cell<Option<u32>> = const { Cell::new(None) };
}

pub fn prevent_default() {
    PREVENT.set(true);
}

pub fn answer(value: Value) {
    ANSWER.with_borrow_mut(|answer| *answer = Some(value));
}

impl Reactor {
    fn tag(&self) -> u32 {
        let tag = self.next.get().wrapping_add(1);
        self.next.set(tag);
        tag
    }
}

#[must_use]
pub fn executor() -> Executor {
    REACTOR.with(|reactor| reactor.executor.clone())
}

pub fn once(handler: impl FnOnce(Event) + 'static) -> u32 {
    REACTOR.with(|reactor| {
        let tag = reactor.tag();
        reactor.once.borrow_mut().insert(tag, Box::new(handler));
        tag
    })
}

pub fn request<T: 'static>(decode: impl FnOnce(Event) -> T + 'static) -> (u32, Completion<T>) {
    let (sender, completion) = oneshot();
    let tag = once(move |event| sender.send(decode(event)));
    (tag, completion)
}

pub fn subscribe<T: 'static>(decode: impl Fn(Event) -> (T, bool) + 'static) -> (u32, Stream<T>) {
    let (feed, items): (Feed<T>, Stream<T>) = stream();
    let tag = REACTOR.with(|reactor| {
        let tag = reactor.tag();
        let handler = move |event| {
            let (item, last) = decode(event);
            feed.push(item);
            last
        };
        reactor.repeating.borrow_mut().insert(tag, Rc::new(handler));
        tag
    });
    (tag, items)
}

pub fn on(handler: impl Fn(Event) + 'static) -> u32 {
    REACTOR.with(|reactor| {
        let tag = reactor.tag();
        let always = move |event| {
            handler(event);
            false
        };
        reactor.repeating.borrow_mut().insert(tag, Rc::new(always));
        tag
    })
}

pub fn unsubscribe(tag: u32) {
    REACTOR.with(|reactor| reactor.repeating.borrow_mut().remove(&tag));
}

#[must_use]
pub fn noop() -> Value {
    let tag = NOOP.get().unwrap_or_else(|| {
        let tag = on(|_| ());
        NOOP.set(Some(tag));
        tag
    });
    js::callback(tag, false, 0)
}

pub fn dispatch(tag: u32, event: &Event) {
    let once = REACTOR.with(|reactor| reactor.once.borrow_mut().remove(&tag));
    if let Some(handler) = once {
        handler(*event);
    } else {
        deliver_repeating(tag, *event);
    }
}

fn deliver_repeating(tag: u32, event: Event) {
    let handler = REACTOR.with(|reactor| reactor.repeating.borrow().get(&tag).cloned());
    let last = handler.map(|handler| handler(event));
    if last == Some(true) {
        REACTOR.with(|reactor| reactor.repeating.borrow_mut().remove(&tag));
    }
}

extern "C" fn deliver_event(tag: u32, failed: u32, extra: u32, value: u32) -> u32 {
    let event = Event::new(failed != 0, extra, Handle::new(value));
    dispatch(tag, &event);
    executor().run();
    if PREVENT.take() {
        let _ = event.value().call(PREVENT_DEFAULT, &[]);
    }
    ANSWER.take().map_or(NO_ANSWER, |answer| answer.into_handle().raw())
}

pub fn attach() {
    let handler: extern "C" fn(u32, u32, u32, u32) -> u32 = deliver_event;
    raw::js_set_handler(u32::try_from(handler as usize).unwrap_or_default());
}
