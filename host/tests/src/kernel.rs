use host_browser::js::{self, Arg, Js, Value};

pub const IRQ_AT: u32 = 0x1000;
pub const SCRATCH_AT: u32 = 0x100;
pub const REPLY_AT: u32 = 0x200;
pub const MESSAGE_AT: u32 = 0x300;
pub const BLOCK_AT: u32 = 0x400;
pub const FOREVER_NS: u64 = 1_000_000_000_000_000;
pub const MONOTONIC_CLOCK: u32 = 1;
pub const BLOCK_ANSWER: i64 = 42;
pub const ORIGINAL_ANSWER: i64 = 7;
pub const JIT_SLOT: u32 = 3;
pub const TABLE_SIZE: u32 = 8;
pub const SUBSCRIPTION_BYTES: usize = 48;

const MEMORY_MAX_PAGES: u32 = 65536;
const CLOCK_ID_AT: usize = 16;
const TIMEOUT_AT: usize = 24;
const INITRD_SECTION: &str = "bekernel.initrd";
const CMDLINE_SECTION: &str = "bekernel.cmdline";
const INITRD_BYTES: [u8; 4] = [1, 2, 3, 4];
const COMMAND_LINE: &str = "console=hvc0";
const WASM_NAMESPACE: &str = "WebAssembly";
const MODULE_CLASS: &str = "Module";

pub const EXIT: &str = r#"(import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))"#;
pub const ARGS_SIZES: &str =
    r#"(import "wasi_snapshot_preview1" "args_sizes_get" (func $args_sizes (param i32 i32) (result i32)))"#;
pub const FD_WRITE: &str =
    r#"(import "wasi_snapshot_preview1" "fd_write" (func $fd_write (param i32 i32 i32 i32) (result i32)))"#;
pub const CLOCK_TIME: &str = r#"(import "wasi_snapshot_preview1" "clock_time_get" (func $clock_time (param i32 i64 i32) (result i32)))"#;
pub const RANDOM_GET: &str =
    r#"(import "wasi_snapshot_preview1" "random_get" (func $random_get (param i32 i32) (result i32)))"#;
pub const POLL_ONEOFF: &str =
    r#"(import "wasi_snapshot_preview1" "poll_oneoff" (func $poll (param i32 i32 i32 i32) (result i32)))"#;
pub const SWITCH_TO: &str =
    r#"(import "bekernel" "wasm_switch_to" (func $switch_to (param i64 i64 i32 i32) (result i64)))"#;
pub const JIT_CAPS: &str = r#"(import "bekernel" "kw_host_jit_caps" (func $jit_caps (result i32)))"#;
pub const JIT_COMPILE: &str =
    r#"(import "bekernel" "kw_host_jit_compile" (func $jit_compile (param i64 i64 i32 i32) (result i32)))"#;
pub const JIT_FREE: &str = r#"(import "bekernel" "kw_host_jit_free" (func $jit_free (param i32)))"#;
pub const CPU_START: &str =
    r#"(import "bekernel" "wasm_cpu_start" (func $cpu_start (param i32 i64) (result i32)))"#;
pub const CPU_COUNT: &str = r#"(import "bekernel" "wasm_cpu_count" (func $cpu_count (result i32)))"#;
pub const INIT_FLAG: &str = r#"(import "bekernel" "wasm_init_flag" (func $init_flag (result i64)))"#;

pub const BLOCK_TYPE: &str = "(type $block (func (param i64 i64 i64 i64) (result i64)))";

#[derive(Debug, Clone)]
pub struct Kernel {
    pub imports: Vec<&'static str>,
    pub start: String,
    pub fork: String,
    pub extra: String,
    pub data: Vec<(u32, Vec<u8>)>,
    pub sections: Vec<(String, Vec<u8>)>,
    pub shared: bool,
    pub init_flag_at: Option<u32>,
    pub table: Option<u32>,
}

impl Default for Kernel {
    fn default() -> Self {
        Self {
            imports: Vec::new(),
            start: String::new(),
            fork: String::new(),
            extra: String::new(),
            data: Vec::new(),
            sections: boot_sections(),
            shared: false,
            init_flag_at: None,
            table: None,
        }
    }
}

#[must_use]
pub fn boot_sections() -> Vec<(String, Vec<u8>)> {
    vec![
        (INITRD_SECTION.to_owned(), INITRD_BYTES.to_vec()),
        (CMDLINE_SECTION.to_owned(), COMMAND_LINE.as_bytes().to_vec()),
    ]
}

#[must_use]
pub fn escaped(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("\\{byte:02x}")).collect::<Vec<String>>().concat()
}

#[must_use]
pub fn exit_with(code: i64) -> String {
    format!("(call $exit (i32.const {code}))")
}

#[must_use]
pub fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|value| value.to_le_bytes()).collect()
}

#[must_use]
pub fn subscription(clock: u32, timeout_ns: u64) -> Vec<u8> {
    let mut bytes = vec![0_u8; SUBSCRIPTION_BYTES];
    bytes[CLOCK_ID_AT..CLOCK_ID_AT + 4].copy_from_slice(&clock.to_le_bytes());
    bytes[TIMEOUT_AT..TIMEOUT_AT + 8].copy_from_slice(&timeout_ns.to_le_bytes());
    bytes
}

impl Kernel {
    #[must_use]
    pub fn halting(code: i64) -> Self {
        Self { start: exit_with(code), ..Self::default() }
    }

    #[must_use]
    pub fn text(&self) -> String {
        let imports = self.imports.join("\n");
        let shared = if self.shared { " shared" } else { "" };
        let table = self.table.map_or_else(String::new, |size| {
            format!("(table (export \"__indirect_function_table\") {size} funcref)")
        });
        let flag = self.init_flag_at.map_or_else(String::new, |at| {
            format!("(global (export \"__wasm_init_memory_flag\") i32 (i32.const {at}))")
        });
        let data = self
            .data
            .iter()
            .map(|(at, bytes)| format!("(data (i32.const {at}) \"{}\")", escaped(bytes)))
            .collect::<Vec<String>>()
            .concat();
        let sections = self
            .sections
            .iter()
            .map(|(name, bytes)| format!("(@custom \"{name}\" (after last) \"{}\")", escaped(bytes)))
            .collect::<Vec<String>>()
            .concat();
        format!(
            "(module\n{BLOCK_TYPE}\n{EXIT}\n{imports}\n(import \"env\" \"memory\" (memory 1 {MEMORY_MAX_PAGES}{shared}))\n\
             {table}\n(global (export \"wasm_host_irqs\") i32 (i32.const {IRQ_AT}))\n{flag}\n\
             (func (export \"_start\") {start})\n\
             (func (export \"ret_from_fork\") (param i64 i64) {fork})\n{extra}\n{data}\n{sections})",
            start = self.start,
            fork = self.fork,
            extra = self.extra,
        )
    }

    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        wat::parse_str(self.text()).map_err(|error| error.to_string())
    }

    pub fn module(&self) -> Result<Value, String> {
        module_of(&self.bytes()?)
    }
}

pub fn module_of(bytes: &[u8]) -> Result<Value, String> {
    let view = js::own_view(bytes.as_ptr().addr(), bytes.len()).map_err(|error| error.text())?;
    js::construct_in(WASM_NAMESPACE, MODULE_CLASS, &[Arg::from(&view)]).map_err(|error| error.text())
}

#[must_use]
pub fn block_module(answer: i64, shared: bool) -> Vec<u8> {
    let shared = if shared { " shared" } else { "" };
    let text = format!(
        "(module (import \"env\" \"memory\" (memory 1 {MEMORY_MAX_PAGES}{shared}))\n\
         (import \"env\" \"table\" (table {TABLE_SIZE} funcref))\n\
         (func (export \"f\") (param i64 i64 i64 i64) (result i64) (i64.const {answer})))"
    );
    wat::parse_str(text).unwrap_or_default()
}
