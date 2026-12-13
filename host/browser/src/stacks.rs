use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use crate::abi;
use crate::abi::must;
use crate::js::{self, Arg, Js, Outcome, UNDEFINED, Value};
use crate::reactor::{self, Event};
use device_kit::number::exact_u32;
use host_core::{Handle, StackHost, Stacks, Task};

const WEB_ASSEMBLY: &str = "WebAssembly";
const PROMISING: &str = "promising";
const PROMISE: &str = "Promise";
const WITH_RESOLVERS: &str = "withResolvers";
const RESOLVE: &str = "resolve";
const REJECT: &str = "reject";
const EXPORTS: &str = "exports";
const SYMBOL: &str = "Symbol";
const DROPPED_DESCRIPTION: &str = "bekernel stack dropped";
const QUEUE_MICROTASK: &str = "queueMicrotask";
const MESSAGE_CHANNEL: &str = "MessageChannel";
const PORT_ONE: &str = "port1";
const PORT_TWO: &str = "port2";
const ON_MESSAGE: &str = "onmessage";
const POST_MESSAGE: &str = "postMessage";
const YIELD_RESULT: u32 = 0;
const NO_CLOSURE: u32 = 0;
const RETURNED: u32 = 1;
const TRAPPED: u32 = 2;
const UNKNOWN_TASK: u32 = 3;
const STARTED: u32 = 4;
const START_FAILED: u32 = 5;
const NAME_MEMBER: usize = 0;
const MESSAGE_MEMBER: usize = 1;
const STACK_MEMBER: usize = 2;
const DEFAULT_ERROR_NAME: &str = "Error";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackEvent {
    Returned,
    Trapped(Handle),
    UnknownTask(u32),
    Started,
    StartFailed(Handle),
}

impl StackEvent {
    #[must_use]
    pub fn decode(event: Event) -> Option<Self> {
        match event.extra {
            RETURNED => Some(Self::Returned),
            TRAPPED => Some(Self::Trapped(event.keep())),
            UNKNOWN_TASK => Some(Self::UnknownTask(exact_u32(event.value().number()).unwrap_or_default())),
            STARTED => Some(Self::Started),
            START_FAILED => Some(Self::StartFailed(event.keep())),
            _ => None,
        }
    }
}

#[must_use]
pub fn describe_error(error: Handle) -> String {
    if !abi::is_error_object(error) {
        return abi::error_string_of(error);
    }
    let member = |index| abi::error_member_of(error, index);
    let name =
        member(NAME_MEMBER).filter(|name| !name.is_empty()).unwrap_or_else(|| DEFAULT_ERROR_NAME.to_owned());
    let message = member(MESSAGE_MEMBER).unwrap_or_default();
    let head = format!("{name}: {message}");
    match member(STACK_MEMBER).filter(|stack| !stack.is_empty()) {
        None => head,
        Some(stack) if !message.is_empty() && stack.contains(&message) => stack,
        Some(stack) => format!("{head}\n{stack}"),
    }
}

#[must_use]
pub fn error_reason(error: Handle) -> String {
    abi::error_string_of(error)
}

#[must_use]
pub fn suspend_with(promise: Handle) -> i32 {
    -i32::try_from(promise.raw()).unwrap_or(i32::MAX)
}

#[must_use]
pub fn suspend_forever() -> i32 {
    suspend_with(abi::new_promise())
}

#[derive(Debug, Clone, Copy)]
struct Wiring {
    machine: u32,
    fork: Handle,
    fork_tag: u32,
    failed_tag: u32,
}

#[derive(Debug, Clone, Copy)]
struct Turns {
    port: Handle,
}

thread_local! {
    static WIRING: Cell<Option<Wiring>> = const { Cell::new(None) };
    static FORKS: RefCell<VecDeque<(Task, Task)>> = const { RefCell::new(VecDeque::new()) };
    static WAITING: RefCell<VecDeque<Handle>> = const { RefCell::new(VecDeque::new()) };
    static TURNS: Cell<Option<Turns>> = const { Cell::new(None) };
    static DROPPED: Cell<Option<Handle>> = const { Cell::new(None) };
    static CLOSED: Cell<bool> = const { Cell::new(false) };
    static STACKS: Stacks<BrowserStacks> = Stacks::new(BrowserStacks);
}

#[derive(Debug)]
struct BrowserStacks;

fn resolvers() -> Handle {
    must(js::global(PROMISE).call(WITH_RESOLVERS, &[])).into_handle()
}

fn dropped_mark() -> Handle {
    DROPPED.get().unwrap_or_else(|| {
        let mark =
            must(js::apply(js::global(SYMBOL), UNDEFINED, &[Arg::from(DROPPED_DESCRIPTION)])).into_handle();
        DROPPED.set(Some(mark));
        mark
    })
}

fn settle_with(pair: Handle, member: &'static str, value: Arg<'_>) {
    let settler = must(pair.get(member));
    must(js::apply(settler.handle(), UNDEFINED, &[value]));
    abi::release(pair);
}

fn wiring() -> Option<Wiring> {
    WIRING.get()
}

fn microtask(tag: u32) {
    let callback = js::callback(tag, false, NO_CLOSURE);
    must(js::GLOBAL.call(QUEUE_MICROTASK, &[Arg::from(&callback)]));
}

fn run_next_fork(_: Event) {
    let (Some(wiring), Some((previous, next))) = (wiring(), FORKS.with_borrow_mut(VecDeque::pop_front))
    else {
        return;
    };
    let (from, to) = (js::bigint(previous), js::bigint(next));
    let started = js::apply(wiring.fork, UNDEFINED, &[Arg::from(&from), Arg::from(&to)]);
    let finished = started.and_then(|promise| {
        let returned = js::callback(wiring.machine, false, RETURNED);
        let trapped = js::callback(wiring.failed_tag, true, NO_CLOSURE);
        js::then_pair(&promise, &returned, &trapped)
    });
    if let Err(error) = finished {
        reactor::dispatch(wiring.machine, &Event::new(true, TRAPPED, error.handle()));
    }
}

fn forward_trap(event: Event) {
    let Some(wiring) = wiring() else { return };
    if event.value().is(dropped_mark()) {
        return;
    }
    reactor::dispatch(wiring.machine, &Event::new(true, TRAPPED, event.value()));
}

fn release_waiter_turn(_: Event) {
    let waiter = WAITING.with_borrow_mut(VecDeque::pop_front);
    match waiter {
        Some(pair) if !CLOSED.get() => settle_with(pair, RESOLVE, Arg::from(YIELD_RESULT)),
        Some(_) | None => {}
    }
}

fn turns() -> Turns {
    TURNS.get().unwrap_or_else(|| {
        let channel = must(js::construct_global(MESSAGE_CHANNEL, &[]));
        let tag = reactor::on(release_waiter_turn);
        let listener = js::callback(tag, false, NO_CLOSURE);
        must(must(channel.get(PORT_ONE)).set(ON_MESSAGE, &listener));
        let turns = Turns { port: must(channel.get(PORT_TWO)).into_handle() };
        TURNS.set(Some(turns));
        turns
    })
}

impl StackHost for BrowserStacks {
    fn pending(&self) -> Handle {
        resolvers()
    }

    fn dropped(&self) -> Handle {
        let pair = resolvers();
        let rejection = must(pair.get(REJECT));
        must(js::apply(rejection.handle(), UNDEFINED, &[Arg::Handle(dropped_mark())]));
        pair
    }

    fn resume(&self, parked: Handle, previous: Task) {
        settle_with(parked, RESOLVE, Arg::from(&js::bigint(previous)));
    }

    fn reject_dropped(&self, parked: Handle) {
        settle_with(parked, REJECT, Arg::Handle(dropped_mark()));
    }

    fn discard(&self, parked: Handle) {
        abi::release(parked);
    }

    fn fork_later(&self, previous: Task, next: Task) {
        let Some(wiring) = wiring() else { return };
        FORKS.with_borrow_mut(|forks| forks.push_back((previous, next)));
        microtask(wiring.fork_tag);
    }

    fn unknown_task(&self, next: Task) {
        let Some(wiring) = wiring() else { return };
        let number = js::number(js::wide_signed(next));
        reactor::dispatch(wiring.machine, &Event::new(true, UNKNOWN_TASK, number.handle()));
    }

    fn yield_turn(&self) -> Handle {
        let pair = resolvers();
        WAITING.with_borrow_mut(|waiting| waiting.push_back(pair));
        must(turns().port.call(POST_MESSAGE, &[Arg::from(YIELD_RESULT)]));
        pair
    }

    fn close(&self) {
        CLOSED.set(true);
    }
}

fn started(promise: Outcome, tag: u32) {
    let finished = promise.and_then(|promise| {
        let succeeded = js::callback(tag, false, STARTED);
        let failed = js::callback(tag, true, START_FAILED);
        js::then_pair(&promise, &succeeded, &failed)
    });
    if let Err(error) = finished {
        reactor::dispatch(tag, &Event::new(true, START_FAILED, error.handle()));
    }
}

fn promising(instance: Handle, name: &str) -> Outcome {
    let function = instance.get(EXPORTS)?.get_text(name)?;
    js::global(WEB_ASSEMBLY).call(PROMISING, &[Arg::from(&function)])
}

pub fn attach_stacks(instance: Handle, tag: u32, fork: &str) -> Result<(), Handle> {
    let attached = promising(instance, fork).map_err(Value::into_handle)?.into_handle();
    let wiring = Wiring {
        machine: tag,
        fork: attached,
        fork_tag: reactor::on(run_next_fork),
        failed_tag: reactor::on(forward_trap),
    };
    WIRING.set(Some(wiring));
    Ok(())
}

pub fn start_stacks(instance: Handle, tag: u32, entry: &str) {
    started(promising(instance, entry).and_then(|entry| js::apply(entry.handle(), UNDEFINED, &[])), tag);
}

pub fn start_stacks_with(instance: Handle, tag: u32, entry: &str, argument: u64) {
    let argument = js::bigint(i64::from_ne_bytes(argument.to_ne_bytes()));
    started(
        promising(instance, entry)
            .and_then(|entry| js::apply(entry.handle(), UNDEFINED, &[Arg::from(&argument)])),
        tag,
    );
}

pub fn close_stacks() {
    STACKS.with(Stacks::close);
}

#[must_use]
pub fn stack_activity() -> f64 {
    STACKS.with(|stacks| js::wide(stacks.activity()))
}

#[must_use]
pub fn new_promise() -> Handle {
    resolvers()
}

pub fn resolve_promise(pair: Handle, value: i32) {
    settle_with(pair, RESOLVE, Arg::from(f64::from(value)));
}

#[must_use]
pub fn switch_to_suspending(previous: Task, next: Task, is_new: bool, previous_dead: bool) -> i32 {
    suspend_with(STACKS.with(|stacks| stacks.switch_to(previous, next, is_new, previous_dead)))
}

#[must_use]
pub fn yield_suspending() -> i32 {
    suspend_with(STACKS.with(Stacks::yield_now))
}

pub fn drop_task(task: Task) {
    STACKS.with(|stacks| stacks.drop_task(task));
}
