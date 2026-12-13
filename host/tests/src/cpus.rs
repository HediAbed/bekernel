use host_browser::abi;
use host_core::{
    CAP_AVAILABLE, CAP_MEMORY32, CAP_SHARED, CAP_SIMD, CAP_TABLE, CAP_TAIL, ExitInfo, ExitKind, FromWorker,
};

use crate::boot::{Boot, Machine, Outcome};
use crate::harness::{Case, Run, asynchronous, ensure, ensure_eq};
use crate::kernel::{
    ARGS_SIZES, BLOCK_ANSWER, BLOCK_AT, CLOCK_TIME, CPU_COUNT, CPU_START, FD_WRITE, FOREVER_NS, INIT_FLAG,
    IRQ_AT, JIT_CAPS, JIT_COMPILE, JIT_FREE, JIT_SLOT, Kernel, MESSAGE_AT, MONOTONIC_CLOCK, ORIGINAL_ANSWER,
    POLL_ONEOFF, RANDOM_GET, REPLY_AT, SCRATCH_AT, SWITCH_TO, TABLE_SIZE, block_module, exit_with,
    subscription, words,
};
use crate::kernels::{exit_of, reader_of, run};

const INIT_FLAG_AT: u32 = 0x500;
const WAIT_WORD_AT: u32 = 0x600;
const SUBSCRIPTION_AT: u32 = 0x700;
const IOVEC_AT: u32 = 0x800;
const TEXT_AT: u32 = 0x900;
const HIGH_BLOCK_AT: u32 = 0x8001_0000;
const HIGH_SCRATCH_AT: u32 = 0x8002_0000;
const HIGH_MEMORY_MIB: u32 = 2100;
const BIG_AT: u32 = 0x20000;
const BIG_BYTES: usize = 600_000;
const BIG_PATTERN: usize = 251;
const BIG_MEMORY_MIB: u32 = 64;
const INIT_FLAG_DONE: u32 = 2;
const SECONDARY_IDLE: i32 = 42;
const STDOUT: u32 = 1;
const STDERR: u32 = 2;
const REALTIME_CLOCK: u32 = 0;
const UNKNOWN_CLOCK: u32 = 9;
const INVALID_ARGUMENT: i32 = 28;
const BAD_DESCRIPTOR: i32 = 8;
const FAULT: i32 = 21;
const PANIC_CODE: i32 = 253;
const TRAP_CODE: i32 = 254;
const FATAL_CODE: i32 = 255;
const WOKEN_CODE: i32 = 5;
const NOT_SUPPORTED: i32 = -38;
const FIRST_TASK: u32 = 1;
const SECOND_TASK: i32 = 2;
const SECOND_CPU: u32 = 1;
const THIRD_CPU: u32 = 2;
const CPUS: u32 = 2;
const ALL_WAITERS: i32 = -1;
const OUT_OF_MEMORY: i32 = -256;
const RANDOM_BYTES: u32 = 8;
const HIGH_WORD_AT: u32 = SCRATCH_AT + 4;
const HIGH_WORD_SHIFT: u32 = 24;
const PANIC_TEXT: &str = "boom";
const CONSOLE_TEXT: &str = "from the second cpu";
const DRAIN_POLL_MS: f64 = 1.0;
const SECONDARY_ENTRY: &str = "kw_secondary_entry";

pub fn cases() -> Vec<Case> {
    vec![
        asynchronous(
            "writes what a secondary CPU prints into the console ring where the reader of the page takes it",
            secondary_console,
        ),
        asynchronous(
            "waits for the reader when a secondary CPU prints more than the ring holds and delivers all of it in order",
            secondary_big_output,
        ),
        asynchronous(
            "keeps what a secondary CPU wrote to its error stream for the panic report",
            secondary_panic,
        ),
        asynchronous(
            "refuses a write to a descriptor that is neither the console nor the error stream",
            refuses_other_descriptor,
        ),
        asynchronous("ends the machine with the code a secondary CPU exits with", secondary_exit),
        asynchronous(
            "reports a trap of a secondary CPU with its number and the error that caused it",
            secondary_trap,
        ),
        asynchronous(
            "stops the machine and names the import a secondary CPU called that only CPU 0 serves",
            only_cpu_zero,
        ),
        asynchronous(
            "stops the machine when the kernel has no secondary entry for the CPU it starts",
            no_secondary_entry,
        ),
        asynchronous(
            "stops the machine when the data segments of the kernel are not initialised for a new instance",
            flag_not_done,
        ),
        asynchronous("starts the secondary entry with the idle task the kernel gave the CPU", idle_task),
        asynchronous(
            "tells a secondary CPU how many CPUs there are and where the data segment flag is",
            count_and_flag,
        ),
        asynchronous("refuses to start another CPU from a secondary CPU", refuses_third_cpu),
        asynchronous(
            "writes the clocks into guest memory for a secondary CPU and refuses a clock it does not know",
            secondary_clocks,
        ),
        asynchronous(
            "fills guest memory with random bytes for a secondary CPU and faults for an address outside it",
            secondary_random,
        ),
        asynchronous(
            "wakes a kernel that idles for ever when a secondary CPU raises an interrupt",
            raises_an_interrupt,
        ),
        asynchronous(
            "installs a compiled block for a secondary CPU, calls it, and puts the original back when the kernel frees it",
            secondary_jit,
        ),
        asynchronous(
            "compiles for a secondary CPU a block that lies above two gigabytes of guest memory and writes the clock there",
            above_two_gigabytes,
        ),
        asynchronous(
            "tells a secondary CPU that compiling is available with a shared memory and the vector instructions the engine has",
            secondary_capabilities,
        ),
        asynchronous(
            "starts a new task on a secondary CPU, switches to it and back and gives the first task the one that switched",
            secondary_switch,
        ),
    ]
}

struct Smp {
    secondary: Option<String>,
    imports: Vec<&'static str>,
    fork: String,
    extra: String,
    data: Vec<(u32, Vec<u8>)>,
    table: Option<u32>,
    flag: bool,
}

impl Default for Smp {
    fn default() -> Self {
        Self {
            secondary: None,
            imports: Vec::new(),
            fork: String::new(),
            extra: String::new(),
            data: Vec::new(),
            table: None,
            flag: true,
        }
    }
}

impl Smp {
    fn secondary(body: &str) -> Self {
        Self { secondary: Some(body.to_owned()), ..Self::default() }
    }

    fn with(mut self, imports: &[&'static str]) -> Self {
        self.imports.extend_from_slice(imports);
        self
    }

    fn kernel(self) -> Kernel {
        let start = format!(
            "(drop (call $cpu_start (i32.const {SECOND_CPU}) (i64.const {SECONDARY_IDLE})))\
             (drop (call $poll (i32.const {SUBSCRIPTION_AT}) (i32.const {REPLY_AT}) (i32.const 1) (i32.const {MESSAGE_AT})))\
             {}",
            exit_with(i64::from(WOKEN_CODE))
        );
        let entry = self.secondary.map_or_else(String::new, |body| {
            format!("(func (export \"{SECONDARY_ENTRY}\") (param $idle i64) {body})\n")
        });
        let mut data = vec![(SUBSCRIPTION_AT, subscription(MONOTONIC_CLOCK, FOREVER_NS))];
        if self.flag {
            data.push((INIT_FLAG_AT, words(&[INIT_FLAG_DONE])));
        }
        data.extend(self.data);
        let mut imports = vec![CPU_START, POLL_ONEOFF];
        imports.extend(self.imports);
        Kernel {
            imports,
            start,
            fork: self.fork,
            extra: format!("{entry}{}", self.extra),
            data,
            shared: true,
            init_flag_at: self.flag.then_some(INIT_FLAG_AT),
            table: self.table,
            ..Kernel::default()
        }
    }
}

fn ring_boot(memory_mib: Option<u32>) -> Result<(Boot, host_core::Handle), String> {
    let ring = abi::new_memory(host_core::console_ring_pages(), true).map_err(abi::error_message_of)?;
    let boot = Boot {
        cpus: CPUS,
        console: Some(ring),
        memory_mib: memory_mib.unwrap_or(crate::boot::MEMORY_MIB),
        ..Boot::default()
    };
    Ok((boot, ring))
}

async fn run_smp(kernel: Smp) -> Result<(Outcome, host_core::Handle), String> {
    run_smp_with(kernel, None).await
}

async fn run_smp_with(kernel: Smp, memory_mib: Option<u32>) -> Result<(Outcome, host_core::Handle), String> {
    let (boot, ring) = ring_boot(memory_mib)?;
    let outcome = run(&kernel.kernel(), &boot).await?;
    Ok((outcome, ring))
}

async fn exit_of_secondary(kernel: Smp) -> Result<ExitInfo, String> {
    exit_of(&run_smp(kernel).await?.0)
}

async fn code_of(kernel: Smp) -> Result<i32, String> {
    Ok(exit_of_secondary(kernel).await?.code)
}

fn write_to(descriptor: u32) -> String {
    format!(
        "(drop (call $fd_write (i32.const {descriptor}) (i32.const {IOVEC_AT}) (i32.const 1) (i32.const {REPLY_AT})))"
    )
}

fn text_data(text: &str) -> Vec<(u32, Vec<u8>)> {
    vec![
        (IOVEC_AT, words(&[TEXT_AT, u32::try_from(text.len()).unwrap_or_default()])),
        (TEXT_AT, text.as_bytes().to_vec()),
    ]
}

fn secondary_console() -> Run {
    Box::pin(async {
        let kernel = Smp {
            data: text_data(CONSOLE_TEXT),
            ..Smp::secondary(&format!("{}{}", write_to(STDOUT), exit_with(0)))
        }
        .with(&[FD_WRITE]);
        let (outcome, ring) = run_smp(kernel).await?;
        let exit = exit_of(&outcome)?;
        ensure_eq(&(exit.kind, exit.code), &(ExitKind::Halt, 0), "the exit")?;
        let bytes = reader_of(ring)?.take().unwrap_or_default();
        ensure_eq(&String::from_utf8_lossy(&bytes).into_owned(), &CONSOLE_TEXT.to_owned(), "the ring")
    })
}

fn big_pattern() -> Vec<u8> {
    (0..BIG_BYTES).map(|index| u8::try_from(index % BIG_PATTERN).unwrap_or_default()).collect()
}

fn fill_big() -> String {
    format!(
        "(local $at i32)\
         (loop $fill\
           (i32.store8 (i32.add (i32.const {BIG_AT}) (local.get $at)) (i32.rem_u (local.get $at) (i32.const {BIG_PATTERN})))\
           (local.set $at (i32.add (local.get $at) (i32.const 1)))\
           (br_if $fill (i32.lt_u (local.get $at) (i32.const {BIG_BYTES}))))"
    )
}

fn secondary_big_output() -> Run {
    Box::pin(async {
        let kernel = Smp {
            data: vec![(IOVEC_AT, words(&[BIG_AT, u32::try_from(BIG_BYTES).unwrap_or_default()]))],
            ..Smp::secondary(&format!("{}{}{}", fill_big(), write_to(STDOUT), exit_with(0)))
        }
        .with(&[FD_WRITE]);
        let (boot, ring) = ring_boot(Some(BIG_MEMORY_MIB))?;
        let reader = reader_of(ring)?;
        let machine = Machine::spawn()?;
        machine.ready().await?;
        machine.boot(&boot, &kernel.kernel())?;
        let mut received = Vec::new();
        let mut exited = false;
        let deadline = abi::monotonic() + crate::boot::DEADLINE_MS;
        while received.len() < BIG_BYTES || !exited {
            ensure(abi::monotonic() < deadline, || format!("only {} bytes arrived", received.len()))?;
            received.extend(reader.take().unwrap_or_default());
            let waited = machine.until(DRAIN_POLL_MS, |message| matches!(message, FromWorker::Exit(_))).await;
            exited = machine.outcome().exit().is_some();
            if !exited && waited.is_err() && machine.outcome().boot_error().is_some() {
                machine.terminate();
                return Err(format!("the boot failed: {:?}", machine.outcome().boot_error()));
            }
        }
        machine.terminate();
        ensure(received == big_pattern(), || {
            format!("the ring delivered {} bytes out of order", received.len())
        })
    })
}

fn secondary_panic() -> Run {
    Box::pin(async {
        let kernel = Smp {
            data: text_data(PANIC_TEXT),
            ..Smp::secondary(&format!("{}{}", write_to(STDERR), exit_with(i64::from(PANIC_CODE))))
        }
        .with(&[FD_WRITE]);
        let (outcome, _) = run_smp(kernel).await?;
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

fn refuses_other_descriptor() -> Run {
    Box::pin(async {
        let kernel = Smp {
            data: text_data(PANIC_TEXT),
            ..Smp::secondary(&format!(
                "(call $exit (call $fd_write (i32.const 3) (i32.const {IOVEC_AT}) (i32.const 1) (i32.const {REPLY_AT})))"
            ))
        }
        .with(&[FD_WRITE]);
        ensure_eq(&code_of(kernel).await?, &BAD_DESCRIPTOR, "the answer for another descriptor")
    })
}

fn secondary_exit() -> Run {
    Box::pin(async {
        let exit = exit_of_secondary(Smp::secondary(&exit_with(i64::from(SECOND_TASK)))).await?;
        ensure_eq(
            &(exit.kind, exit.code, exit.reason.as_str()),
            &(ExitKind::Halt, SECOND_TASK, "halt"),
            "the exit",
        )
    })
}

fn secondary_trap() -> Run {
    Box::pin(async {
        let (outcome, _) = run_smp(Smp::secondary("unreachable")).await?;
        let exit = exit_of(&outcome)?;
        ensure_eq(&(exit.kind, exit.code), &(ExitKind::Trap, TRAP_CODE), "the exit")?;
        ensure(exit.reason.starts_with("CPU 1: RuntimeError: unreachable"), || format!("{:?}", exit.reason))?;
        ensure(outcome.logs().iter().any(|line| line.starts_with("[host] wasm trap: CPU 1: ")), || {
            format!("{:?}", outcome.logs())
        })
    })
}

fn only_cpu_zero() -> Run {
    Box::pin(async {
        let kernel = Smp::secondary(&format!(
            "(drop (call $args_sizes (i32.const {SCRATCH_AT}) (i32.const {SCRATCH_AT})))"
        ))
        .with(&[ARGS_SIZES]);
        let exit = exit_of_secondary(kernel).await?;
        ensure_eq(&(exit.kind, exit.code), &(ExitKind::Fatal, FATAL_CODE), "the exit")?;
        ensure_eq(
            &exit.reason.as_str(),
            &"CPU 1: the kernel called wasi_snapshot_preview1.args_sizes_get, which only CPU 0's host serves",
            "the reason",
        )
    })
}

fn no_secondary_entry() -> Run {
    Box::pin(async {
        let exit = exit_of_secondary(Smp::default()).await?;
        ensure_eq(
            &(exit.kind, exit.reason.as_str()),
            &(ExitKind::Fatal, "CPU 1: the kernel does not export kw_secondary_entry"),
            "the exit",
        )
    })
}

fn flag_not_done() -> Run {
    Box::pin(async {
        let kernel = Smp { flag: false, ..Smp::secondary(&exit_with(0)) };
        let exit = exit_of_secondary(kernel).await?;
        ensure_eq(
            &(exit.kind, exit.reason.as_str()),
            &(
                ExitKind::Fatal,
                "CPU 1: the data segment flag at 0 is 0, expected 2: a new instance would initialise the memory again",
            ),
            "the exit",
        )
    })
}

fn idle_task() -> Run {
    Box::pin(async {
        let kernel = Smp::secondary("(call $exit (i32.wrap_i64 (local.get $idle)))");
        ensure_eq(&code_of(kernel).await?, &SECONDARY_IDLE, "the idle task")
    })
}

fn count_and_flag() -> Run {
    Box::pin(async {
        let count = Smp::secondary("(call $exit (call $cpu_count))").with(&[CPU_COUNT]);
        ensure_eq(&code_of(count).await?, &i32::try_from(CPUS).unwrap_or_default(), "the CPU count")?;
        let flag = Smp::secondary("(call $exit (i32.wrap_i64 (call $init_flag)))").with(&[INIT_FLAG]);
        ensure_eq(&code_of(flag).await?, &i32::try_from(INIT_FLAG_AT).unwrap_or_default(), "the flag address")
    })
}

fn refuses_third_cpu() -> Run {
    Box::pin(async {
        let kernel =
            Smp::secondary(&format!("(call $exit (call $cpu_start (i32.const {THIRD_CPU}) (i64.const 0)))"));
        ensure_eq(&code_of(kernel).await?, &NOT_SUPPORTED, "the answer for another CPU")
    })
}

fn clock_body(id: u32, finish: &str) -> String {
    format!(
        "(local $status i32)\
         (local.set $status (call $clock_time (i32.const {id}) (i64.const 0) (i32.const {SCRATCH_AT})))\
         {finish}"
    )
}

fn secondary_clocks() -> Run {
    Box::pin(async {
        let wall = Smp::secondary(&clock_body(
            REALTIME_CLOCK,
            &format!(
                "(call $exit (i32.shr_u (i32.load (i32.const {HIGH_WORD_AT})) (i32.const {HIGH_WORD_SHIFT})))"
            ),
        ))
        .with(&[CLOCK_TIME]);
        let wall_code = code_of(wall).await?;
        ensure(wall_code > 0, || format!("the high word of the wall clock was {wall_code}"))?;
        let monotonic = Smp::secondary(&clock_body(
            MONOTONIC_CLOCK,
            &format!(
                "(call $exit (i32.or (i32.load (i32.const {SCRATCH_AT})) (i32.load (i32.const {HIGH_WORD_AT}))))"
            ),
        ))
        .with(&[CLOCK_TIME]);
        let monotonic_code = code_of(monotonic).await?;
        ensure(monotonic_code != 0, || "the monotonic clock wrote nothing".to_owned())?;
        let unknown = Smp::secondary(&clock_body(UNKNOWN_CLOCK, "(call $exit (local.get $status))"))
            .with(&[CLOCK_TIME]);
        ensure_eq(&code_of(unknown).await?, &INVALID_ARGUMENT, "the answer for an unknown clock")
    })
}

fn secondary_random() -> Run {
    Box::pin(async {
        let filled = Smp::secondary(&format!(
            "(drop (call $random_get (i32.const {SCRATCH_AT}) (i32.const {RANDOM_BYTES})))\
             (call $exit (i32.or (i32.load (i32.const {SCRATCH_AT})) (i32.load (i32.const {HIGH_WORD_AT}))))"
        ))
        .with(&[RANDOM_GET]);
        let code = code_of(filled).await?;
        ensure(code != 0, || "the random bytes are zero".to_owned())?;
        let outside = Smp::secondary(&format!(
            "(call $exit (call $random_get (i32.const {OUT_OF_MEMORY}) (i32.const {RANDOM_BYTES})))"
        ))
        .with(&[RANDOM_GET]);
        ensure_eq(&code_of(outside).await?, &FAULT, "the answer for an address outside memory")
    })
}

fn raises_an_interrupt() -> Run {
    Box::pin(async {
        let kernel = Smp::secondary(&format!(
            "(drop (i32.atomic.rmw.or (i32.const {IRQ_AT}) (i32.const 1)))\
             (drop (memory.atomic.notify (i32.const {IRQ_AT}) (i32.const {ALL_WAITERS})))\
             (drop (memory.atomic.wait32 (i32.const {WAIT_WORD_AT}) (i32.const 0) (i64.const -1)))"
        ));
        let exit = exit_of_secondary(kernel).await?;
        ensure_eq(&(exit.kind, exit.code), &(ExitKind::Halt, WOKEN_CODE), "the exit")
    })
}

fn jit_state(smp: Smp, at: u32) -> Smp {
    Smp {
        imports: smp.imports,
        extra: format!(
            "(func $original (type $block) (i64.const {ORIGINAL_ANSWER}))\n\
             (elem (i32.const 1) func $original $original $original $original)"
        ),
        table: Some(TABLE_SIZE),
        data: vec![(at, block_module(BLOCK_ANSWER, true))],
        ..smp
    }
    .with(&[JIT_CAPS, JIT_COMPILE, JIT_FREE])
}

fn compile_at(at: u32) -> String {
    format!(
        "(drop (call $jit_compile (i64.const {at}) (i64.const {}) (i32.const {JIT_SLOT}) (i32.const 0)))",
        block_module(BLOCK_ANSWER, true).len()
    )
}

fn call_slot() -> String {
    format!(
        "(i32.wrap_i64 (call_indirect (type $block) (i64.const 0) (i64.const 0) (i64.const 0) (i64.const 0) (i32.const {JIT_SLOT})))"
    )
}

fn secondary_jit() -> Run {
    Box::pin(async {
        let installed = jit_state(
            Smp::secondary(&format!("{}(call $exit {})", compile_at(BLOCK_AT), call_slot())),
            BLOCK_AT,
        );
        ensure_eq(&code_of(installed).await?, &i32::try_from(BLOCK_ANSWER).unwrap_or_default(), "the block")?;
        let freed = jit_state(
            Smp::secondary(&format!(
                "{}(call $jit_free (i32.const {JIT_SLOT}))(call $exit {})",
                compile_at(BLOCK_AT),
                call_slot()
            )),
            BLOCK_AT,
        );
        ensure_eq(
            &code_of(freed).await?,
            &i32::try_from(ORIGINAL_ANSWER).unwrap_or_default(),
            "the function of the freed slot",
        )
    })
}

fn above_two_gigabytes() -> Run {
    Box::pin(async {
        let compiled = jit_state(
            Smp::secondary(&format!("{}(call $exit {})", compile_at(HIGH_BLOCK_AT), call_slot())),
            HIGH_BLOCK_AT,
        );
        let (outcome, _) = run_smp_with(compiled, Some(HIGH_MEMORY_MIB)).await?;
        let exit = exit_of(&outcome)?;
        ensure_eq(
            &(exit.kind, exit.code),
            &(ExitKind::Halt, i32::try_from(BLOCK_ANSWER).unwrap_or_default()),
            "the block above two gigabytes",
        )?;
        let stamped = Smp::secondary(&format!(
            "(drop (call $clock_time (i32.const {MONOTONIC_CLOCK}) (i64.const 0) (i32.const {HIGH_SCRATCH_AT})))\
             (call $exit (i32.or (i32.load (i32.const {HIGH_SCRATCH_AT})) (i32.load (i32.const {}))))",
            HIGH_SCRATCH_AT + 4
        ))
        .with(&[CLOCK_TIME]);
        let (outcome, _) = run_smp_with(stamped, Some(HIGH_MEMORY_MIB)).await?;
        let exit = exit_of(&outcome)?;
        ensure(exit.code != 0, || "the clock above two gigabytes wrote nothing".to_owned())
    })
}

fn secondary_capabilities() -> Run {
    Box::pin(async {
        let kernel = jit_state(Smp::secondary("(call $exit (call $jit_caps))"), BLOCK_AT);
        let simd = if abi::has_simd() { CAP_SIMD } else { 0 };
        let tail = if abi::has_tail_calls() { CAP_TAIL } else { 0 };
        let wanted = CAP_AVAILABLE | CAP_MEMORY32 | CAP_SHARED | CAP_TABLE | simd | tail;
        ensure_eq(&code_of(kernel).await?, &wanted, "the capabilities")
    })
}

fn secondary_switch() -> Run {
    Box::pin(async {
        let mut kernel = Smp::secondary(&format!(
            "(call $exit (i32.wrap_i64 (call $switch_to (i64.const {FIRST_TASK}) (i64.const {SECOND_TASK}) (i32.const 1) (i32.const 0))))"
        ))
        .with(&[SWITCH_TO]);
        "(drop (call $switch_to (local.get 1) (local.get 0) (i32.const 0) (i32.const 0)))"
            .clone_into(&mut kernel.fork);
        ensure_eq(&code_of(kernel).await?, &SECOND_TASK, "the task that switched back")
    })
}
