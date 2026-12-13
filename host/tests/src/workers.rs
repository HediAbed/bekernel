use host_browser::js::OWN_MEMORY;
use host_browser::{BrowserControl, abi};
use host_core::{
    BootStage, ControlWord, ControlWriter, EvdevEvent, EvdevOp, ExitKind, FromWorker, Progress, SizeRequest,
    ToWorker, Wire,
};

use crate::boot::{Boot, DEADLINE_MS, Machine};
use crate::harness::{Case, Run, asynchronous, ensure, ensure_eq};
use crate::kernel::{
    FOREVER_NS, Kernel, MESSAGE_AT, MONOTONIC_CLOCK, POLL_ONEOFF, REPLY_AT, SCRATCH_AT, subscription,
};
use crate::kernels::exit_of;

const QUIET_MS: f64 = 200.0;
const UNKNOWN_KIND: u32 = 99;
const KEY_A_CODE: f64 = 30.0;
const KEY_DOWN: f64 = 1.0;
const FRAME_WANTED: i32 = 1;
const FRAME_DROPPED: i32 = 0;
const FIRST_EVENT_TAKEN: i32 = 1;
const IDLE_WAITING: i32 = 1;
const DISPLAY: SizeRequest = SizeRequest { width: 640, height: 480, dpi: None };

pub fn cases() -> Vec<Case> {
    vec![
        asynchronous("says it is ready before it is told anything", ready_first),
        asynchronous(
            "boots a kernel through its stages, reports it started and then the exit it asked for",
            boots_through_stages,
        ),
        asynchronous("refuses a kernel without the bundled initramfs and command line", refuses_bare_kernel),
        asynchronous("boots only once however often it is asked", boots_once),
        asynchronous("tells the page about a message it cannot read and keeps working", unreadable_message),
        asynchronous(
            "takes the events the page wrote into the shared ring when it is kicked and drops a frame request without a screen",
            takes_events,
        ),
        asynchronous(
            "stops the machine when the kernel ends and tells the page nothing more afterwards",
            silent_after_exit,
        ),
    ]
}

fn waiting() -> Kernel {
    Kernel {
        imports: vec![POLL_ONEOFF],
        start: format!(
            "(loop $again\
               (drop (call $poll (i32.const {SCRATCH_AT}) (i32.const {REPLY_AT}) (i32.const 1) (i32.const {MESSAGE_AT})))\
               (br_if $again (i32.eqz (i32.load (i32.const {MESSAGE_AT})))))\
             (call $exit (i32.load (i32.const {MESSAGE_AT})))"
        ),
        data: vec![(SCRATCH_AT, subscription(MONOTONIC_CLOCK, FOREVER_NS))],
        ..Kernel::default()
    }
}

fn is_exit(message: &FromWorker) -> bool {
    matches!(message, FromWorker::Exit(_))
}

fn ready_first() -> Run {
    Box::pin(async {
        let machine = Machine::spawn()?;
        machine.ready().await?;
        machine.terminate();
        ensure_eq(&machine.seen(), &vec![FromWorker::Ready], "what the worker said first")
    })
}

fn boots_through_stages() -> Run {
    Box::pin(async {
        let outcome = crate::kernels::run(&Kernel::halting(0), &Boot::default()).await?;
        let exit = exit_of(&outcome)?;
        ensure_eq(&(exit.code, exit.kind), &(0, ExitKind::Halt), "the exit")?;
        let stages: Vec<&str> = outcome
            .progress()
            .iter()
            .map(|progress| match progress {
                Progress::Memory { .. } => "memory",
                Progress::Instantiate => "instantiate",
                Progress::Start => "start",
                _ => "other",
            })
            .collect();
        ensure_eq(&stages, &vec!["memory", "instantiate", "start"], "the stages")?;
        let position = |wanted: fn(&FromWorker) -> bool| outcome.messages.iter().position(wanted);
        let started = position(|message| matches!(message, FromWorker::Started { .. }));
        let exited = position(is_exit);
        ensure(started.is_some() && started < exited, || format!("the order was {:?}", outcome.messages))
    })
}

fn refuses_bare_kernel() -> Run {
    Box::pin(async {
        let bare = Kernel { sections: Vec::new(), ..Kernel::halting(0) };
        let outcome = crate::kernels::run(&bare, &Boot::default()).await?;
        let (stage, message) = outcome.boot_error().ok_or("the boot did not fail")?;
        ensure_eq(&stage, &BootStage::Boot, "the failing stage")?;
        ensure(message.contains("does not contain an initial file system and a command line"), || {
            format!("{message:?}")
        })
    })
}

fn boots_once() -> Run {
    Box::pin(async {
        let machine = Machine::spawn()?;
        machine.ready().await?;
        machine.boot(&Boot::default(), &Kernel::halting(0))?;
        machine.boot(&Boot::default(), &Kernel::halting(0))?;
        machine.until(DEADLINE_MS, is_exit).await?;
        let _ = machine.until(QUIET_MS, |_| false).await;
        machine.terminate();
        let exits = machine.seen().iter().filter(|message| is_exit(message)).count();
        ensure_eq(&exits, &1, "how often the kernel exited")
    })
}

fn unreadable_message() -> Run {
    Box::pin(async {
        let machine = Machine::spawn()?;
        machine.ready().await?;
        machine.post_wire(&Wire::plain(UNKNOWN_KIND, Vec::new()));
        machine.until(DEADLINE_MS, |message| matches!(message, FromWorker::Log(_))).await?;
        let log = machine.seen().iter().find_map(|message| match message {
            FromWorker::Log(line) => Some(line.clone()),
            _ => None,
        });
        ensure(
            log.is_some_and(|line| line.contains("the kernel worker received an invalid message")),
            || "the worker did not say it".to_owned(),
        )?;
        machine.boot(&Boot::default(), &Kernel::halting(0))?;
        machine.until(DEADLINE_MS, is_exit).await?;
        machine.terminate();
        Ok(())
    })
}

fn takes_events() -> Run {
    Box::pin(async {
        let machine = Machine::spawn()?;
        machine.ready().await?;
        machine.boot(&Boot { display: Some(DISPLAY), ..Boot::default() }, &waiting())?;
        machine.until(DEADLINE_MS, |message| matches!(message, FromWorker::Started { .. })).await?;
        let mut writer = ControlWriter::new(BrowserControl::new(machine.control(), OWN_MEMORY));
        writer.push(EvdevEvent { op: EvdevOp::Key, first: KEY_A_CODE, second: KEY_DOWN });
        ensure(
            writer.want_frame()
                || abi::load(machine.control(), ControlWord::FrameWant.index()) == FRAME_WANTED,
            || "the frame request was not written".to_owned(),
        )?;
        machine.post(&ToWorker::Kick);
        let deadline = abi::monotonic() + DEADLINE_MS;
        let taken = |control| {
            abi::load(control, ControlWord::EventTail.index()) == FIRST_EVENT_TAKEN
                && abi::load(control, ControlWord::FrameWant.index()) == FRAME_DROPPED
        };
        while !taken(machine.control()) {
            ensure(abi::monotonic() < deadline, || "the worker did not take the event".to_owned())?;
            let _ = machine.until(1.0, |_| false).await;
        }
        let idle = abi::load(machine.control(), ControlWord::Idle.index());
        machine.terminate();
        ensure(idle == IDLE_WAITING || idle == 0, || format!("the idle word is {idle}"))
    })
}

fn silent_after_exit() -> Run {
    Box::pin(async {
        let machine = Machine::spawn()?;
        machine.ready().await?;
        machine.boot(&Boot::default(), &Kernel::halting(0))?;
        machine.until(DEADLINE_MS, is_exit).await?;
        let count = machine.seen().len();
        machine.post(&ToWorker::Kick);
        machine.post(&ToWorker::Sync);
        let _ = machine.until(QUIET_MS, |_| false).await;
        machine.terminate();
        ensure_eq(&machine.seen().len(), &count, "how many messages arrived after the exit")
    })
}
