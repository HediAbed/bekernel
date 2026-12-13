use host_browser::{BrowserConsoleReader, abi};
use host_core::{
    BootStage, CAP_AVAILABLE, CAP_MEMORY32, CAP_SIMD, CAP_TABLE, CAP_TAIL, ConsoleReader, ExitKind, Progress,
};

use crate::boot::{Boot, MEMORY_MIB, Machine, Outcome};
use crate::harness::{Case, Run, asynchronous, ensure, ensure_eq};
use crate::kernel::{
    ARGS_SIZES, BLOCK_ANSWER, BLOCK_AT, CLOCK_TIME, CPU_START, FD_WRITE, FOREVER_NS, JIT_CAPS, JIT_COMPILE,
    JIT_FREE, JIT_SLOT, Kernel, MESSAGE_AT, MONOTONIC_CLOCK, ORIGINAL_ANSWER, POLL_ONEOFF, REPLY_AT,
    SCRATCH_AT, SWITCH_TO, TABLE_SIZE, block_module, exit_with, subscription, words,
};

const HUGE_MIB: u32 = 100_000;
const COMMAND_LINE_ARGUMENTS: i64 = 2;
const CONSOLE_STRIDE: u32 = 64;
const IOVEC_BYTES: u32 = 8;
const STDOUT: u32 = 1;
const STDERR: u32 = 2;
const CONSOLE_TEXT: &str = "console line";
const SECOND_CONSOLE_TEXT: &str = "second";
const PANIC_TEXT: &str = "boom";
const PANIC_CODE: i32 = 253;
const TRAP_CODE: i32 = 254;
const REALTIME_CLOCK: u32 = 0;
const UNKNOWN_CLOCK: u32 = 9;
const INVALID_ARGUMENT: i32 = 28;
const WAIT_MS: f64 = 5.0;
const WAIT_NS: u64 = 5_000_000;
const FIRST_TASK: u32 = 1;
const SECOND_TASK: u32 = 2;
const UNKNOWN_TASK: u32 = 99;
const HOST_CODE_LENGTH: u32 = 6;
const REFUSED_COMPILE: i32 = -1;
const HIGH_WORD_AT: u32 = SCRATCH_AT + 4;
const HIGH_WORD_SHIFT: u32 = 24;
const IDLE_MS: f64 = 300.0;
const WASM_HEADER: [u8; 8] = [0, 97, 115, 109, 1, 0, 0, 0];
const GARBAGE: [u8; 3] = [1, 2, 3];
const GARBAGE_PATCH: [u8; 4] = [1, 2, 3, 4];
const PATCH_SECTION: &str = "bekernel.kernel.smp.kwpatch";
const CUSTOM_SECTION_ID: u8 = 0;
const TWO_CPUS: u32 = 2;

pub fn cases() -> Vec<Case> {
    vec![
        asynchronous(
            "boots a kernel through the memory, instantiate and start stages and reports the halt it asks for",
            stages_and_halt,
        ),
        asynchronous(
            "falls back to a smaller memory when the first size cannot be allocated and says so",
            falls_back,
        ),
        asynchronous(
            "refuses to boot when no memory size can be allocated and names every failure",
            refuses_without_memory,
        ),
        asynchronous(
            "gives the kernel its program name and the bundled command line as arguments",
            gives_arguments,
        ),
        asynchronous(
            "hands what the kernel writes to its console to the page and counts the bytes",
            console_output,
        ),
        asynchronous(
            "writes what an SMP kernel prints into the console ring where the reader of the page takes it",
            smp_console_ring,
        ),
        asynchronous(
            "drops what an SMP kernel prints once the page has closed the console ring",
            smp_closed_ring,
        ),
        asynchronous("reports a panic with what the kernel wrote to its error stream", reports_a_panic),
        asynchronous(
            "writes the wall clock into guest memory as nanoseconds and refuses a clock it does not know",
            clocks,
        ),
        asynchronous("answers a poll at once when its deadline has passed", poll_at_once),
        asynchronous("suspends the kernel in a poll until the time it asked for has passed", poll_waits),
        asynchronous("keeps a kernel that waits for ever idle until the machine is stopped", idles_for_ever),
        asynchronous("reports a trap of the kernel with the error that caused it", reports_a_trap),
        asynchronous(
            "starts a new task, switches to it and back and gives the first task the one that switched",
            switches_tasks,
        ),
        asynchronous("stops the machine when the kernel switches to a task nobody parked", unknown_task),
        asynchronous("says what the host can compile and how", jit_capabilities),
        asynchronous(
            "installs a translated block into a table slot, calls it and gives the slot back its function when freed",
            jit_install_and_free,
        ),
        asynchronous("refuses bytes that are no module and says why once", jit_refuses_garbage),
        asynchronous(
            "accepts a sync request when no disk keeps data and the kernel goes on",
            sync_without_disks,
        ),
        asynchronous(
            "compiles the bytes of a kernel and derives nothing from a bundle that carries no patch",
            compiles_bytes,
        ),
        asynchronous(
            "names the stage and the reason when a kernel cannot be compiled or its patch is not one",
            names_compile_failures,
        ),
    ]
}

pub async fn run(kernel: &Kernel, boot: &Boot) -> Result<Outcome, String> {
    Machine::run(boot, kernel).await
}

pub fn exit_of(outcome: &Outcome) -> Result<host_core::ExitInfo, String> {
    outcome.exit().ok_or_else(|| format!("the machine did not exit: {:?}", outcome.messages))
}

pub async fn exit_code(kernel: &Kernel) -> Result<i32, String> {
    Ok(exit_of(&run(kernel, &Boot::default()).await?)?.code)
}

fn console_writes(texts: &[&str], descriptor: u32) -> String {
    texts
        .iter()
        .enumerate()
        .map(|(index, _)| {
            let iovec = SCRATCH_AT + u32::try_from(index).unwrap_or_default() * IOVEC_BYTES;
            format!(
                "(drop (call $fd_write (i32.const {descriptor}) (i32.const {iovec}) (i32.const 1) (i32.const {REPLY_AT})))"
            )
        })
        .collect::<Vec<String>>()
        .concat()
}

fn console_data(texts: &[&str]) -> Vec<(u32, Vec<u8>)> {
    let at = |index: usize| MESSAGE_AT + u32::try_from(index).unwrap_or_default() * CONSOLE_STRIDE;
    let iovecs: Vec<u32> = texts
        .iter()
        .enumerate()
        .flat_map(|(index, text)| [at(index), u32::try_from(text.len()).unwrap_or_default()])
        .collect();
    let mut data = vec![(SCRATCH_AT, words(&iovecs))];
    data.extend(texts.iter().enumerate().map(|(index, text)| (at(index), text.as_bytes().to_vec())));
    data
}

pub fn console_kernel(texts: &[&str], descriptor: u32, exit_code: i64) -> Kernel {
    Kernel {
        imports: vec![FD_WRITE],
        start: format!("{}{}", console_writes(texts, descriptor), exit_with(exit_code)),
        data: console_data(texts),
        ..Kernel::default()
    }
}

fn stages_and_halt() -> Run {
    Box::pin(async {
        let outcome = run(&Kernel::halting(0), &Boot::default()).await?;
        let progress = outcome.progress();
        ensure_eq(
            &progress.first().cloned(),
            &Some(Progress::Memory { mib: MEMORY_MIB, requested_mib: MEMORY_MIB, failures: Vec::new() }),
            "the memory stage",
        )?;
        ensure_eq(&progress.get(1), &Some(&Progress::Instantiate), "the instantiate stage")?;
        ensure_eq(&progress.get(2), &Some(&Progress::Start), "the start stage")?;
        ensure_eq(&progress.len(), &3, "the number of stages")?;
        let exit = exit_of(&outcome)?;
        ensure_eq(&(exit.kind, exit.code, exit.reason.as_str()), &(ExitKind::Halt, 0, "halt"), "the exit")
    })
}

fn falls_back() -> Run {
    Box::pin(async {
        let boot = Boot { memory_mib: HUGE_MIB, fallbacks: vec![MEMORY_MIB], ..Boot::default() };
        let outcome = run(&Kernel::halting(0), &boot).await?;
        let Some(Progress::Memory { mib, requested_mib, failures }) = outcome.progress().first().cloned()
        else {
            return Err("the first stage is not the memory stage".to_owned());
        };
        ensure_eq(&(mib, requested_mib, failures.len()), &(MEMORY_MIB, HUGE_MIB, 1), "the memory stage")?;
        ensure(failures[0].starts_with(&format!("{HUGE_MIB} MiB: ")), || format!("{:?}", failures[0]))?;
        ensure(
            outcome
                .logs()
                .iter()
                .any(|line| line.starts_with(&format!("[host] allocated {MEMORY_MIB} MiB after failing: "))),
            || format!("{:?}", outcome.logs()),
        )
    })
}

fn refuses_without_memory() -> Run {
    Box::pin(async {
        let boot = Boot { memory_mib: HUGE_MIB, ..Boot::default() };
        let outcome = run(&Kernel::halting(0), &boot).await?;
        let (stage, message) = outcome.boot_error().ok_or("the boot did not fail")?;
        ensure_eq(&stage, &BootStage::Boot, "the failing stage")?;
        let wanted = format!("cannot allocate the kernel memory (WebAssembly.Memory): {HUGE_MIB} MiB: ");
        ensure(message.contains(&wanted), || format!("the refusal was {message:?}"))
    })
}

fn gives_arguments() -> Run {
    Box::pin(async {
        let kernel = Kernel {
            imports: vec![ARGS_SIZES],
            start: format!(
                "(drop (call $args_sizes (i32.const {SCRATCH_AT}) (i32.const {HIGH_WORD_AT})))\
                 (call $exit (i32.load (i32.const {SCRATCH_AT})))"
            ),
            ..Kernel::default()
        };
        ensure_eq(
            &exit_code(&kernel).await?,
            &i32::try_from(COMMAND_LINE_ARGUMENTS).unwrap_or_default(),
            "argc",
        )
    })
}

fn console_output() -> Run {
    Box::pin(async {
        let outcome =
            run(&console_kernel(&[CONSOLE_TEXT, SECOND_CONSOLE_TEXT], STDOUT, 0), &Boot::default()).await?;
        let wanted = format!("{CONSOLE_TEXT}{SECOND_CONSOLE_TEXT}");
        ensure_eq(&String::from_utf8_lossy(&outcome.output()).into_owned(), &wanted, "the console output")
    })
}

fn smp_kernel(texts: &[&str]) -> Kernel {
    Kernel { imports: vec![FD_WRITE, CPU_START], shared: true, ..console_kernel(texts, STDOUT, 0) }
}

fn ring_boot() -> Result<(Boot, host_core::Handle), String> {
    let ring = abi::new_memory(host_core::console_ring_pages(), true).map_err(abi::error_message_of)?;
    Ok((Boot { cpus: TWO_CPUS, console: Some(ring), ..Boot::default() }, ring))
}

pub fn reader_of(ring: host_core::Handle) -> Result<ConsoleReader<BrowserConsoleReader>, String> {
    ConsoleReader::new(BrowserConsoleReader::new(ring, host_browser::js::OWN_MEMORY))
        .map_err(|error| error.to_string())
}

fn taken(reader: &ConsoleReader<BrowserConsoleReader>) -> Vec<u8> {
    let mut all = Vec::new();
    while let Some(bytes) = reader.take() {
        all.extend(bytes);
    }
    all
}

fn smp_console_ring() -> Run {
    Box::pin(async {
        let (boot, ring) = ring_boot()?;
        let outcome = run(&smp_kernel(&[CONSOLE_TEXT, SECOND_CONSOLE_TEXT]), &boot).await?;
        exit_of(&outcome)?;
        let wanted = format!("{CONSOLE_TEXT}{SECOND_CONSOLE_TEXT}");
        ensure_eq(&String::from_utf8_lossy(&taken(&reader_of(ring)?)).into_owned(), &wanted, "the ring")
    })
}

fn smp_closed_ring() -> Run {
    Box::pin(async {
        let (boot, ring) = ring_boot()?;
        let reader = reader_of(ring)?;
        reader.close();
        let outcome = run(&smp_kernel(&[CONSOLE_TEXT]), &boot).await?;
        exit_of(&outcome)?;
        ensure_eq(&reader.take(), &None, "what the closed ring holds")
    })
}

fn reports_a_panic() -> Run {
    Box::pin(async {
        let outcome =
            run(&console_kernel(&[PANIC_TEXT], STDERR, i64::from(PANIC_CODE)), &Boot::default()).await?;
        let exit = exit_of(&outcome)?;
        ensure_eq(
            &(exit.kind, exit.code, exit.reason),
            &(ExitKind::Panic, PANIC_CODE, format!("panic: {PANIC_TEXT}")),
            "the exit",
        )?;
        ensure(outcome.logs().contains(&format!("[host] kernel panic: {PANIC_TEXT}")), || {
            format!("{:?}", outcome.logs())
        })
    })
}

fn clock_kernel(id: u32, result: &str) -> Kernel {
    Kernel {
        imports: vec![CLOCK_TIME],
        start: format!(
            "(local $status i32)\
             (local.set $status (call $clock_time (i32.const {id}) (i64.const 0) (i32.const {SCRATCH_AT})))\
             {result}"
        ),
        ..Kernel::default()
    }
}

fn clocks() -> Run {
    Box::pin(async {
        let wall = clock_kernel(
            REALTIME_CLOCK,
            &format!(
                "(call $exit (i32.shr_u (i32.load (i32.const {HIGH_WORD_AT})) (i32.const {HIGH_WORD_SHIFT})))"
            ),
        );
        let wall_code = exit_code(&wall).await?;
        ensure(wall_code > 0, || format!("the high word of the wall clock was {wall_code}"))?;
        let unknown = clock_kernel(UNKNOWN_CLOCK, "(call $exit (local.get $status))");
        ensure_eq(&exit_code(&unknown).await?, &INVALID_ARGUMENT, "the answer for an unknown clock")?;
        let monotonic = clock_kernel(MONOTONIC_CLOCK, "(call $exit (local.get $status))");
        ensure_eq(&exit_code(&monotonic).await?, &0, "the answer for the monotonic clock")
    })
}

fn waiting(timeout_ns: u64) -> Kernel {
    Kernel {
        imports: vec![POLL_ONEOFF],
        start: format!(
            "(loop $again\
               (drop (call $poll (i32.const {SCRATCH_AT}) (i32.const {REPLY_AT}) (i32.const 1) (i32.const {MESSAGE_AT})))\
               (br_if $again (i32.eqz (i32.load (i32.const {MESSAGE_AT})))))\
             (call $exit (i32.load (i32.const {MESSAGE_AT})))"
        ),
        data: vec![(SCRATCH_AT, subscription(MONOTONIC_CLOCK, timeout_ns))],
        ..Kernel::default()
    }
}

fn poll_at_once() -> Run {
    Box::pin(async { ensure_eq(&exit_code(&waiting(0)).await?, &1, "the number of events") })
}

fn poll_waits() -> Run {
    Box::pin(async {
        let started = abi::monotonic();
        let code = exit_code(&waiting(WAIT_NS)).await?;
        ensure_eq(&code, &1, "the number of events")?;
        let elapsed = abi::monotonic() - started;
        ensure(elapsed >= WAIT_MS - 1.0, || format!("the wait took {elapsed} ms"))
    })
}

fn idles_for_ever() -> Run {
    Box::pin(async {
        let machine = Machine::spawn()?;
        machine.ready().await?;
        machine.boot(&Boot::default(), &waiting(FOREVER_NS))?;
        machine
            .until(crate::boot::DEADLINE_MS, |message| {
                matches!(message, host_core::FromWorker::Started { .. })
            })
            .await?;
        let quiet = machine.until(IDLE_MS, |message| matches!(message, host_core::FromWorker::Exit(_))).await;
        machine.terminate();
        ensure(quiet.is_err(), || "a kernel that waits for ever exited".to_owned())?;
        ensure(machine.outcome().exit().is_none(), || "a kernel that waits for ever exited".to_owned())
    })
}

fn reports_a_trap() -> Run {
    Box::pin(async {
        let kernel = Kernel { start: "unreachable".to_owned(), ..Kernel::default() };
        let outcome = run(&kernel, &Boot::default()).await?;
        let exit = exit_of(&outcome)?;
        ensure_eq(&(exit.kind, exit.code), &(ExitKind::Trap, TRAP_CODE), "the exit")?;
        ensure(exit.reason.contains("unreachable"), || format!("the reason was {:?}", exit.reason))?;
        ensure(outcome.logs().iter().any(|line| line.starts_with("[host] wasm trap: RuntimeError")), || {
            format!("{:?}", outcome.logs())
        })
    })
}

fn switch_kernel(first: u32, second: u32, is_new: u32, exit_on_return: bool) -> Kernel {
    let call = format!(
        "(call $switch_to (i64.const {first}) (i64.const {second}) (i32.const {is_new}) (i32.const 0))"
    );
    let start =
        if exit_on_return { format!("(call $exit (i32.wrap_i64 {call}))") } else { format!("(drop {call})") };
    Kernel {
        imports: vec![SWITCH_TO],
        start,
        fork: "(drop (call $switch_to (local.get 1) (local.get 0) (i32.const 0) (i32.const 0)))".to_owned(),
        ..Kernel::default()
    }
}

fn switches_tasks() -> Run {
    Box::pin(async {
        let code = exit_code(&switch_kernel(FIRST_TASK, SECOND_TASK, 1, true)).await?;
        ensure_eq(&code, &i32::try_from(SECOND_TASK).unwrap_or_default(), "the task that switched back")
    })
}

fn unknown_task() -> Run {
    Box::pin(async {
        let outcome = run(&switch_kernel(FIRST_TASK, UNKNOWN_TASK, 0, false), &Boot::default()).await?;
        let exit = exit_of(&outcome)?;
        ensure_eq(
            &(exit.kind, exit.reason.as_str()),
            &(ExitKind::Fatal, "switch to unknown task 0x63"),
            "the exit",
        )?;
        ensure(outcome.logs().contains(&"[host] fatal: switch to unknown task 0x63".to_owned()), || {
            format!("{:?}", outcome.logs())
        })
    })
}

fn jit_kernel(start: &str) -> Kernel {
    Kernel {
        imports: vec![JIT_CAPS, JIT_COMPILE, JIT_FREE],
        start: start.to_owned(),
        extra: format!(
            "(func $original (type $block) (i64.const {ORIGINAL_ANSWER}))\n\
             (elem (i32.const 1) func $original $original $original $original)"
        ),
        table: Some(TABLE_SIZE),
        data: vec![(BLOCK_AT, block_module(BLOCK_ANSWER, false))],
        ..Kernel::default()
    }
}

fn compiled() -> String {
    format!(
        "(drop (call $jit_compile (i64.const {BLOCK_AT}) (i64.const {}) (i32.const {JIT_SLOT}) (i32.const 0)))",
        block_module(BLOCK_ANSWER, false).len()
    )
}

fn called_slot() -> String {
    format!(
        "(call $exit (i32.wrap_i64 (call_indirect (type $block) (i64.const 0) (i64.const 0) (i64.const 0) (i64.const 0) (i32.const {JIT_SLOT}))))"
    )
}

fn jit_capabilities() -> Run {
    Box::pin(async {
        let kernel = jit_kernel("(call $exit (call $jit_caps))");
        let simd = if abi::has_simd() { CAP_SIMD } else { 0 };
        let tail = if abi::has_tail_calls() { CAP_TAIL } else { 0 };
        let wanted = CAP_AVAILABLE | CAP_MEMORY32 | CAP_TABLE | simd | tail;
        ensure_eq(&exit_code(&kernel).await?, &wanted, "the capabilities")
    })
}

fn jit_install_and_free() -> Run {
    Box::pin(async {
        let installed = jit_kernel(&format!("{}{}", compiled(), called_slot()));
        ensure_eq(
            &exit_code(&installed).await?,
            &i32::try_from(BLOCK_ANSWER).unwrap_or_default(),
            "the block",
        )?;
        let freed =
            jit_kernel(&format!("{}(call $jit_free (i32.const {JIT_SLOT})){}", compiled(), called_slot()));
        ensure_eq(
            &exit_code(&freed).await?,
            &i32::try_from(ORIGINAL_ANSWER).unwrap_or_default(),
            "the function of the freed slot",
        )
    })
}

fn jit_refuses_garbage() -> Run {
    Box::pin(async {
        let kernel = jit_kernel(&format!(
            "(call $exit (call $jit_compile (i64.const 0) (i64.const {HOST_CODE_LENGTH}) (i32.const {JIT_SLOT}) (i32.const 0)))"
        ));
        let outcome = run(&kernel, &Boot::default()).await?;
        ensure_eq(&exit_of(&outcome)?.code, &REFUSED_COMPILE, "the answer of the compile")?;
        let wanted = format!("[jit] compile into slot {JIT_SLOT} failed: ");
        ensure(outcome.logs().iter().any(|line| line.starts_with(&wanted)), || {
            format!("{:?}", outcome.logs())
        })
    })
}

fn sync_without_disks() -> Run {
    Box::pin(async {
        let machine = Machine::spawn()?;
        machine.ready().await?;
        machine.boot(&Boot::default(), &waiting(FOREVER_NS))?;
        machine
            .until(crate::boot::DEADLINE_MS, |message| {
                matches!(message, host_core::FromWorker::Started { .. })
            })
            .await?;
        machine.post(&host_core::ToWorker::Sync);
        let quiet = machine.until(IDLE_MS, |message| matches!(message, host_core::FromWorker::Exit(_))).await;
        machine.terminate();
        ensure(quiet.is_err(), || "a sync request ended the machine".to_owned())
    })
}

async fn boot_bytes(kernel: &[u8], cpus: u32) -> Result<Outcome, String> {
    let machine = Machine::spawn()?;
    machine.ready().await?;
    machine.boot_bytes(&Boot { cpus, ..Boot::default() }, kernel);
    machine
        .until(crate::boot::DEADLINE_MS, |message| {
            matches!(message, host_core::FromWorker::Exit(_) | host_core::FromWorker::BootError { .. })
        })
        .await?;
    machine.terminate();
    Ok(machine.outcome())
}

fn compiles_bytes() -> Run {
    Box::pin(async {
        let bytes = Kernel::halting(0).bytes()?;
        for cpus in [1, TWO_CPUS] {
            let outcome = boot_bytes(&bytes, cpus).await?;
            ensure_eq(&exit_of(&outcome)?.kind, &ExitKind::Halt, "how the kernel from bytes ended")?;
        }
        Ok(())
    })
}

fn patch_section() -> Vec<u8> {
    let name = PATCH_SECTION.as_bytes();
    let body_length = 1 + name.len() + GARBAGE_PATCH.len();
    let mut bytes = WASM_HEADER.to_vec();
    bytes.push(CUSTOM_SECTION_ID);
    bytes.push(u8::try_from(body_length).unwrap_or_default());
    bytes.push(u8::try_from(name.len()).unwrap_or_default());
    bytes.extend_from_slice(name);
    bytes.extend_from_slice(&GARBAGE_PATCH);
    bytes
}

fn names_compile_failures() -> Run {
    Box::pin(async {
        let mut garbage = WASM_HEADER.to_vec();
        garbage.extend_from_slice(&GARBAGE);
        let (stage, message) = boot_bytes(&garbage, 1).await?.boot_error().ok_or("the garbage compiled")?;
        ensure_eq(&stage, &BootStage::Compile, "the stage of the compile failure")?;
        ensure(message.starts_with("The kernel could not be compiled: "), || format!("{message:?}"))?;
        let (stage, message) =
            boot_bytes(&patch_section(), TWO_CPUS).await?.boot_error().ok_or("the patch was accepted")?;
        ensure_eq(&stage, &BootStage::Compile, "the stage of the derive failure")?;
        let wanted = "The SMP kernel could not be created from the kernel file: kernel patch: ";
        ensure(message.starts_with(wanted), || format!("{message:?}"))
    })
}
