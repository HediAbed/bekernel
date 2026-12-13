use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::Poll;

use wasmtime::{Caller, Linker, Result, Store, TypedFunc};

use crate::abi::{Fiber, FiberSet, TaskFuture};
use crate::events::StopRequest;
use crate::unwind::Unwind;

pub const KERNEL_MODULE: &str = "bekernel";
const MAX_LIVE_FIBERS: u32 = u32::MAX / 2;
const UNWIND_POLL_LIMIT: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwitchRequest {
    pub previous: u64,
    pub next: u64,
    pub is_new: bool,
    pub previous_dead: bool,
}

#[derive(Debug, Clone, Copy)]
enum Wake {
    Resume(u64),
    Drop,
}

#[derive(Debug, Default)]
pub struct SwitchState {
    request: Option<SwitchRequest>,
    wakes: HashMap<u64, Wake>,
    drops: Vec<u64>,
    halted: bool,
}

pub type SharedSwitch = Arc<Mutex<SwitchState>>;

pub trait SwitchHost {
    fn switch_state(&self) -> SharedSwitch;
}

fn locked(state: &SharedSwitch) -> std::sync::MutexGuard<'_, SwitchState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Parked {
    state: SharedSwitch,
    task: u64,
}

impl Future for Parked {
    type Output = Result<u64>;

    fn poll(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> Poll<Self::Output> {
        match locked(&self.state).wakes.remove(&self.task) {
            Some(Wake::Resume(previous)) => Poll::Ready(Ok(previous)),
            Some(Wake::Drop) => Poll::Ready(Err(Unwind::StackDropped.into_error())),
            None => Poll::Pending,
        }
    }
}

async fn switch(state: SharedSwitch, request: SwitchRequest) -> Result<i64> {
    {
        let mut shared = locked(&state);
        if shared.halted {
            return Err(Unwind::StackDropped.into_error());
        }
        shared.request = Some(request);
    }
    if request.previous_dead {
        return Err(Unwind::StackDropped.into_error());
    }
    let resumed = Parked { state, task: request.previous }.await?;
    Ok(resumed.cast_signed())
}

pub fn define<T: SwitchHost + Send + 'static>(linker: &mut Linker<T>) -> Result<()> {
    linker.func_wrap_async(
        KERNEL_MODULE,
        "wasm_switch_to",
        |caller: Caller<'_, T>, (previous, next, is_new, previous_dead): (i64, i64, i32, i32)| {
            let state = caller.data().switch_state();
            let request = SwitchRequest {
                previous: previous.cast_unsigned(),
                next: next.cast_unsigned(),
                is_new: is_new != 0,
                previous_dead: previous_dead != 0,
            };
            Box::new(switch(state, request))
        },
    )?;
    linker.func_wrap(KERNEL_MODULE, "wasm_stack_drop", |caller: Caller<'_, T>, task: i64| {
        locked(&caller.data().switch_state()).drops.push(task.cast_unsigned());
    })?;
    Ok(())
}

pub enum StartCall {
    Primary(TypedFunc<(), ()>),
    Secondary(TypedFunc<i64, ()>, i64),
}

pub struct Entry {
    pub start: StartCall,
    pub ret_from_fork: TypedFunc<(i64, i64), ()>,
}

#[derive(Debug)]
pub enum RunEnd {
    Exit(i32),
    Stopped(StopRequest),
    Fatal(String),
    Trap(String),
}

pub struct Scheduler<'s, T: SwitchHost + Send + 'static> {
    fibers: FiberSet<'s, T>,
    parked: HashMap<u64, Fiber<'s>>,
    state: SharedSwitch,
    entry: Entry,
}

impl<'s, T: SwitchHost + Send + 'static> Scheduler<'s, T> {
    pub fn new(store: &'s mut Store<T>, entry: Entry) -> Self {
        store.set_max_fibers(MAX_LIVE_FIBERS);
        let state = store.data().switch_state();
        Self { fibers: FiberSet::new(store), parked: HashMap::new(), state, entry }
    }

    #[must_use]
    pub fn switches(&self) -> u64 {
        self.fibers.polls()
    }

    #[cfg(test)]
    fn parked_tasks(&self) -> usize {
        self.parked.len()
    }

    fn start_task(&mut self) -> Fiber<'s> {
        match &self.entry.start {
            StartCall::Primary(start) => {
                let start = start.clone();
                self.fibers.spawn(|store| -> TaskFuture<'s> {
                    Box::pin(async move { start.call_async(store, ()).await })
                })
            }
            StartCall::Secondary(entry, idle) => {
                let (entry, idle) = (entry.clone(), *idle);
                self.fibers.spawn(|store| -> TaskFuture<'s> {
                    Box::pin(async move { entry.call_async(store, idle).await })
                })
            }
        }
    }

    fn fork_task(&mut self, previous: u64, next: u64) -> Fiber<'s> {
        let fork = self.entry.ret_from_fork.clone();
        self.fibers.spawn(|store| -> TaskFuture<'s> {
            Box::pin(
                async move { fork.call_async(store, (previous.cast_signed(), next.cast_signed())).await },
            )
        })
    }

    fn drop_task(&mut self, task: u64, mut fiber: Fiber<'s>) -> std::result::Result<(), Unwind> {
        locked(&self.state).wakes.insert(task, Wake::Drop);
        for _ in 0..UNWIND_POLL_LIMIT {
            if self.fibers.poll(&mut fiber).is_ready() {
                return Ok(());
            }
        }
        Err(Unwind::Fatal(format!("the dropped kernel stack {task:#x} did not unwind")))
    }

    fn apply_pending_drops(&mut self) -> std::result::Result<(), Unwind> {
        let drops = std::mem::take(&mut locked(&self.state).drops);
        for task in drops {
            if let Some(fiber) = self.parked.remove(&task) {
                self.drop_task(task, fiber)?;
            }
        }
        Ok(())
    }

    fn next_task(&mut self, request: SwitchRequest) -> std::result::Result<Fiber<'s>, Unwind> {
        if request.is_new {
            if let Some(stale) = self.parked.remove(&request.next) {
                self.drop_task(request.next, stale)?;
            }
            return Ok(self.fork_task(request.previous, request.next));
        }
        let fiber = self
            .parked
            .remove(&request.next)
            .ok_or_else(|| Unwind::Fatal(format!("switch to unknown task {:#x}", request.next)))?;
        locked(&self.state).wakes.insert(request.next, Wake::Resume(request.previous));
        Ok(fiber)
    }

    fn take_request(&self) -> std::result::Result<SwitchRequest, Unwind> {
        locked(&self.state)
            .request
            .take()
            .ok_or_else(|| Unwind::Fatal("a kernel stack suspended without a switch request".to_owned()))
    }

    fn step(&mut self, mut running: Fiber<'s>) -> std::result::Result<Fiber<'s>, Unwind> {
        match self.fibers.poll(&mut running) {
            Poll::Pending => {
                let request = self.take_request()?;
                self.parked.insert(request.previous, running);
                self.apply_pending_drops()?;
                self.next_task(request)
            }
            Poll::Ready(Ok(())) => {
                Err(Unwind::Fatal("a kernel stack returned from its entry point".to_owned()))
            }
            Poll::Ready(Err(error)) => match error.downcast::<Unwind>() {
                Ok(Unwind::StackDropped) => {
                    let request = self.take_request()?;
                    self.apply_pending_drops()?;
                    self.next_task(request)
                }
                Ok(other) => Err(other),
                Err(trap) => Err(Unwind::Trap(format!("{trap:?}"))),
            },
        }
    }

    fn unwind_parked(&mut self) {
        locked(&self.state).halted = true;
        let tasks: Vec<u64> = self.parked.keys().copied().collect();
        for task in tasks {
            if let Some(fiber) = self.parked.remove(&task) {
                let _ = self.drop_task(task, fiber);
            }
        }
    }

    pub fn run(&mut self) -> RunEnd {
        let mut running = self.start_task();
        let end = loop {
            match self.step(running) {
                Ok(next) => running = next,
                Err(end) => break end,
            }
        };
        self.unwind_parked();
        match end {
            Unwind::Exit(code) => RunEnd::Exit(code),
            Unwind::Stopped(request) => RunEnd::Stopped(request),
            Unwind::Fatal(message) => RunEnd::Fatal(message),
            Unwind::Trap(message) => RunEnd::Trap(message),
            Unwind::StackDropped => RunEnd::Fatal("the last kernel stack was dropped".to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use wasmtime::{Engine, Linker, Module};

    use super::*;
    use crate::engine::{block_on, new_engine};

    struct TestState {
        switch: SharedSwitch,
        trace: Vec<i64>,
    }

    impl SwitchHost for TestState {
        fn switch_state(&self) -> SharedSwitch {
            self.switch.clone()
        }
    }

    const IMPORTS: &str = r#"
        (import "bekernel" "wasm_switch_to" (func $switch (param i64 i64 i32 i32) (result i64)))
        (import "bekernel" "wasm_stack_drop" (func $drop (param i64)))
        (import "host" "trace" (func $trace (param i64)))
        (import "host" "exit" (func $exit (param i32)))
    "#;

    fn engine_and_module(body: &str) -> (Engine, Module) {
        let engine = new_engine().unwrap();
        let text = format!("(module {IMPORTS} {body})");
        let module = Module::new(&engine, wat::parse_str(text).unwrap()).unwrap();
        (engine, module)
    }

    fn run(body: &str) -> (RunEnd, Vec<i64>, usize) {
        let (engine, module) = engine_and_module(body);
        let mut linker: Linker<TestState> = Linker::new(&engine);
        define(&mut linker).unwrap();
        linker
            .func_wrap("host", "trace", |mut caller: Caller<'_, TestState>, value: i64| {
                caller.data_mut().trace.push(value);
            })
            .unwrap();
        linker
            .func_wrap("host", "exit", |_: Caller<'_, TestState>, code: i32| -> Result<()> {
                Err(Unwind::Exit(code).into_error())
            })
            .unwrap();
        let mut store = Store::new(&engine, TestState { switch: SharedSwitch::default(), trace: Vec::new() });
        store.set_epoch_deadline(u64::MAX);
        let instance = block_on(linker.instantiate_async(&mut store, &module)).unwrap();
        let entry = Entry {
            start: StartCall::Primary(instance.get_typed_func(&mut store, "_start").unwrap()),
            ret_from_fork: instance.get_typed_func(&mut store, "ret_from_fork").unwrap(),
        };
        let (end, parked) = {
            let mut scheduler = Scheduler::new(&mut store, entry);
            let end = scheduler.run();
            (end, scheduler.parked_tasks())
        };
        (end, store.data().trace.clone(), parked)
    }

    #[test]
    fn a_new_task_runs_on_its_own_stack_and_a_switch_back_resumes_the_first_where_it_stopped() {
        let (end, trace, parked) = run(r#"
            (func (export "_start")
                (call $trace (i64.const 1))
                (call $trace (call $switch (i64.const 1) (i64.const 2) (i32.const 1) (i32.const 0)))
                (call $exit (i32.const 7)))
            (func (export "ret_from_fork") (param $previous i64) (param $next i64)
                (call $trace (local.get $next))
                (call $trace (local.get $previous))
                (drop (call $switch (local.get $next) (local.get $previous) (i32.const 0) (i32.const 0)))
                unreachable)
        "#);
        assert!(matches!(end, RunEnd::Exit(7)), "{end:?}");
        assert_eq!(trace, [1, 2, 1, 2]);
        assert_eq!(parked, 0);
    }

    #[test]
    fn a_task_that_switches_away_dead_is_unwound_and_later_tasks_still_start() {
        let (end, trace, parked) = run(r#"
            (func (export "_start")
                (call $trace (i64.const 1))
                (call $trace (call $switch (i64.const 1) (i64.const 2) (i32.const 1) (i32.const 0)))
                (call $trace (call $switch (i64.const 1) (i64.const 3) (i32.const 1) (i32.const 0)))
                (call $exit (i32.const 0)))
            (func (export "ret_from_fork") (param $previous i64) (param $next i64)
                (call $trace (i64.mul (local.get $next) (i64.const 10)))
                (drop (call $switch (local.get $next) (local.get $previous) (i32.const 0) (i32.const 1)))
                unreachable)
        "#);
        assert!(matches!(end, RunEnd::Exit(0)), "{end:?}");
        assert_eq!(trace, [1, 20, 2, 30, 3]);
        assert_eq!(parked, 0);
    }

    #[test]
    fn a_dropped_parked_stack_is_gone_and_a_switch_to_it_is_a_kernel_fault() {
        let (end, trace, _) = run(r#"
            (func (export "_start")
                (drop (call $switch (i64.const 1) (i64.const 2) (i32.const 1) (i32.const 0)))
                (call $trace (i64.const 1))
                (call $drop (i64.const 2))
                (drop (call $switch (i64.const 1) (i64.const 2) (i32.const 0) (i32.const 0))))
            (func (export "ret_from_fork") (param $previous i64) (param $next i64)
                (call $trace (i64.const 20))
                (drop (call $switch (local.get $next) (local.get $previous) (i32.const 0) (i32.const 0)))
                (call $trace (i64.const 21)))
        "#);
        assert!(matches!(&end, RunEnd::Fatal(message) if message.contains("unknown task 0x2")), "{end:?}");
        assert_eq!(trace, [20, 1]);
    }

    #[test]
    fn an_exit_unwinds_every_parked_stack() {
        let (end, trace, parked) = run(r#"
            (func (export "_start")
                (drop (call $switch (i64.const 1) (i64.const 2) (i32.const 1) (i32.const 0)))
                (drop (call $switch (i64.const 1) (i64.const 3) (i32.const 1) (i32.const 0)))
                (call $exit (i32.const 5)))
            (func (export "ret_from_fork") (param $previous i64) (param $next i64)
                (call $trace (local.get $next))
                (drop (call $switch (local.get $next) (local.get $previous) (i32.const 0) (i32.const 0)))
                (call $trace (i64.const 99)))
        "#);
        assert!(matches!(end, RunEnd::Exit(5)), "{end:?}");
        assert_eq!(trace, [2, 3]);
        assert_eq!(parked, 0);
    }

    #[test]
    fn a_new_task_that_reuses_the_id_of_a_parked_one_replaces_it() {
        let (end, trace, _) = run(r#"
            (func (export "_start")
                (drop (call $switch (i64.const 1) (i64.const 2) (i32.const 1) (i32.const 0)))
                (drop (call $switch (i64.const 1) (i64.const 2) (i32.const 1) (i32.const 0)))
                (call $exit (i32.const 0)))
            (func (export "ret_from_fork") (param $previous i64) (param $next i64)
                (call $trace (local.get $next))
                (drop (call $switch (local.get $next) (local.get $previous) (i32.const 0) (i32.const 0)))
                (call $trace (i64.const 99)))
        "#);
        assert!(matches!(end, RunEnd::Exit(0)), "{end:?}");
        assert_eq!(trace, [2, 2]);
    }

    #[test]
    fn a_trap_in_a_task_ends_the_run_as_a_trap() {
        let (end, _, _) = run(r#"
            (func (export "_start") unreachable)
            (func (export "ret_from_fork") (param i64 i64))
        "#);
        assert!(matches!(end, RunEnd::Trap(_)), "{end:?}");
    }

    #[test]
    fn a_task_that_returns_from_its_entry_is_a_kernel_fault() {
        let (end, _, _) = run(r#"
            (func (export "_start") (drop (call $switch (i64.const 1) (i64.const 2) (i32.const 1) (i32.const 0))))
            (func (export "ret_from_fork") (param i64 i64))
        "#);
        assert!(matches!(&end, RunEnd::Fatal(message) if message.contains("returned")), "{end:?}");
    }
}
