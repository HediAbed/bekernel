use std::cell::RefCell;
use std::collections::HashMap;

use super::counters::{CounterSnapshot, REGISTER_FLAG};

pub const CAP_AVAILABLE: i32 = 1;
pub const CAP_MEMORY32: i32 = 2;
pub const CAP_SHARED: i32 = 8;
pub const CAP_TABLE: i32 = 16;
pub const CAP_SIMD: i32 = 32;
pub const CAP_TAIL: i32 = 128;
pub const COMPILED: i32 = 0;
pub const REFUSED: i32 = -1;
pub const WARM_FLAG: u32 = 1;
pub const MAX_MODULE_BYTES: u64 = 1 << 20;
const MAX_LOGGED_MESSAGES: u32 = 5;
const RETAINED_NUDGE_COUNT: u64 = 256;
const RETAINED_LIMIT_COUNT: u64 = 2048;
const NUDGE_START_BYTES: f64 = 67_108_864.0;
const NUDGE_MAX_BYTES: f64 = 4_294_967_296.0;
const NUDGE_MIN_BYTES: f64 = 1_048_576.0;
const NUDGE_GROWTH: f64 = 2.0;
const NUDGE_PATIENCE_MS: f64 = 250.0;
pub const FIRST_SLOT: u32 = 1;
pub const TAIL_CALL_PROBE: [u8; 35] = [
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x04, 0x01, 0x60, 0x00, 0x00, 0x03, 0x02, 0x01,
    0x00, 0x04, 0x04, 0x01, 0x70, 0x00, 0x01, 0x0a, 0x09, 0x01, 0x07, 0x00, 0x41, 0x00, 0x13, 0x00, 0x00,
    0x0b,
];
const SUPPRESSED_SUFFIX: &str = " (further JIT messages suppressed)";

#[derive(Debug, Default)]
pub struct JitNotes {
    logged: u32,
}

impl JitNotes {
    pub fn line(&mut self, message: &str) -> Option<String> {
        if self.logged >= MAX_LOGGED_MESSAGES {
            return None;
        }
        self.logged += 1;
        let suppressed = if self.logged == MAX_LOGGED_MESSAGES { SUPPRESSED_SUFFIX } else { "" };
        Some(format!("[jit] {message}{suppressed}"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InstallError {
    #[error("bad slot {0}")]
    BadSlot(u32),
    #[error("{0}")]
    Engine(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Install {
    pub pointer: u64,
    pub length: u64,
    pub slot: u32,
    pub warm: bool,
    pub replaces: bool,
}

pub trait JitEngine {
    type Saved;

    fn has_table(&self) -> bool;
    fn memory_bytes(&self) -> u64;
    fn is_shared(&self) -> bool;
    fn simd_supported(&self) -> bool;
    fn tail_calls_supported(&self) -> bool;
    fn now_ms(&self) -> f64;
    fn log(&self, line: &str);
    fn install(&self, request: Install) -> Result<Option<Self::Saved>, InstallError>;
    fn restore(&self, slot: u32, saved: Self::Saved);
    fn pressure(&self, bytes: f64) -> bool;
}

#[derive(Debug)]
struct State<S> {
    saved: HashMap<u32, S>,
    simd: Option<bool>,
    tail: Option<bool>,
    notes: JitNotes,
    refused_logged: bool,
    freed: u64,
    collected: u64,
    retained: u64,
    nudge_bytes: f64,
    nudge_check_at: f64,
    nudge_check_collected: u64,
    cpu_list: Option<u64>,
}

impl<S> Default for State<S> {
    fn default() -> Self {
        Self {
            saved: HashMap::new(),
            simd: None,
            tail: None,
            notes: JitNotes::default(),
            refused_logged: false,
            freed: 0,
            collected: 0,
            retained: 0,
            nudge_bytes: NUDGE_START_BYTES,
            nudge_check_at: 0.0,
            nudge_check_collected: 0,
            cpu_list: None,
        }
    }
}

#[derive(Debug)]
pub struct JitHost<E: JitEngine> {
    engine: E,
    state: RefCell<State<E::Saved>>,
}

impl<E: JitEngine> JitHost<E> {
    pub fn new(engine: E) -> Self {
        Self { engine, state: RefCell::new(State::default()) }
    }

    pub fn engine(&self) -> &E {
        &self.engine
    }

    pub fn capabilities(&self) -> i32 {
        if !self.engine.has_table() {
            self.warn("the kernel does not export __indirect_function_table: JIT compiler disabled");
            return 0;
        }
        let simd = *self.state.borrow_mut().simd.get_or_insert_with(|| self.engine.simd_supported());
        let shared = if self.engine.is_shared() { CAP_SHARED } else { 0 };
        let vector = if simd { CAP_SIMD } else { 0 };
        let tail = *self.state.borrow_mut().tail.get_or_insert_with(|| self.engine.tail_calls_supported());
        let chaining = if tail { CAP_TAIL } else { 0 };
        CAP_AVAILABLE | CAP_MEMORY32 | CAP_TABLE | shared | vector | chaining
    }

    pub fn counters(&self, word: impl FnMut(u64) -> Option<u64>) -> Option<CounterSnapshot> {
        let registry = self.state.borrow().cpu_list?;
        Some(CounterSnapshot::read(registry, word))
    }

    pub fn compile(&self, pointer: u64, length: u64, slot: u32, flags: u32) -> i32 {
        if flags & REGISTER_FLAG != 0 {
            self.state.borrow_mut().cpu_list = Some(pointer);
            return COMPILED;
        }
        let retained = self.state.borrow().retained;
        if retained >= RETAINED_NUDGE_COUNT {
            self.nudge();
        }
        if self.state.borrow().retained >= RETAINED_LIMIT_COUNT {
            return self.refuse();
        }
        match self.install(pointer, length, slot, flags) {
            Ok(()) => COMPILED,
            Err(error) => {
                self.warn(&format!("compile into slot {slot} failed: {error}"));
                REFUSED
            }
        }
    }

    pub fn free(&self, slot: u32) {
        let saved = self.state.borrow_mut().saved.remove(&slot);
        let Some(saved) = saved else {
            self.warn(&format!("slot {slot} does not contain a compiled block"));
            return;
        };
        self.engine.restore(slot, saved);
        self.count_freed();
    }

    pub fn collected(&self) {
        let mut state = self.state.borrow_mut();
        state.collected += 1;
        state.retained = state.freed.saturating_sub(state.collected);
    }

    fn install(&self, pointer: u64, length: u64, slot: u32, flags: u32) -> Result<(), InstallError> {
        if !self.engine.has_table() {
            return Err(InstallError::Engine("JIT not enabled".to_owned()));
        }
        if slot < FIRST_SLOT {
            return Err(InstallError::BadSlot(slot));
        }
        let in_range = length > 0
            && length <= MAX_MODULE_BYTES
            && pointer.checked_add(length).is_some_and(|end| end <= self.engine.memory_bytes());
        if !in_range {
            return Err(InstallError::Engine(format!("bad module range {pointer}+{length}")));
        }
        let replaces = self.state.borrow().saved.contains_key(&slot);
        let request = Install { pointer, length, slot, warm: flags & WARM_FLAG != 0, replaces };
        let previous = self.engine.install(request)?;
        if let Some(previous) = previous {
            self.state.borrow_mut().saved.insert(slot, previous);
        }
        if replaces {
            self.count_freed();
        }
        Ok(())
    }

    fn count_freed(&self) {
        let mut state = self.state.borrow_mut();
        state.freed += 1;
        state.retained = state.freed.saturating_sub(state.collected);
    }

    fn refuse(&self) -> i32 {
        let mut state = self.state.borrow_mut();
        if !state.refused_logged {
            state.refused_logged = true;
            let retained = state.retained;
            drop(state);
            self.engine.log(&format!(
                "[jit] the browser has not released {retained} unused modules yet: compilation paused"
            ));
        }
        REFUSED
    }

    fn nudge(&self) {
        let now = self.engine.now_ms();
        let bytes = {
            let mut state = self.state.borrow_mut();
            if state.collected != state.nudge_check_collected {
                state.nudge_check_collected = state.collected;
                state.nudge_check_at = now;
            } else if now - state.nudge_check_at >= NUDGE_PATIENCE_MS {
                if state.nudge_check_at > 0.0 && state.nudge_bytes < NUDGE_MAX_BYTES {
                    state.nudge_bytes *= NUDGE_GROWTH;
                }
                state.nudge_check_at = now;
            }
            state.nudge_bytes
        };
        if !self.engine.pressure(bytes) {
            let mut state = self.state.borrow_mut();
            if state.nudge_bytes > NUDGE_MIN_BYTES {
                state.nudge_bytes = (state.nudge_bytes / NUDGE_GROWTH).floor();
            }
        }
    }

    fn warn(&self, message: &str) {
        let line = self.state.borrow_mut().notes.line(message);
        if let Some(line) = line {
            self.engine.log(&line);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    #[derive(Debug, Default)]
    struct Rig {
        table: Cell<bool>,
        shared: Cell<bool>,
        simd: Cell<bool>,
        simd_asked: Cell<u32>,
        tail: Cell<bool>,
        tail_asked: Cell<u32>,
        memory: Cell<u64>,
        now: Cell<f64>,
        lines: RefCell<Vec<String>>,
        installs: RefCell<Vec<Install>>,
        restored: RefCell<Vec<(u32, u32)>>,
        pressured: RefCell<Vec<f64>>,
        pressure_works: Cell<bool>,
        slot_limit: Cell<u32>,
        next_saved: Cell<u32>,
    }

    impl JitEngine for Rig {
        type Saved = u32;

        fn has_table(&self) -> bool {
            self.table.get()
        }

        fn memory_bytes(&self) -> u64 {
            self.memory.get()
        }

        fn is_shared(&self) -> bool {
            self.shared.get()
        }

        fn simd_supported(&self) -> bool {
            self.simd_asked.set(self.simd_asked.get() + 1);
            self.simd.get()
        }

        fn tail_calls_supported(&self) -> bool {
            self.tail_asked.set(self.tail_asked.get() + 1);
            self.tail.get()
        }

        fn now_ms(&self) -> f64 {
            self.now.get()
        }

        fn log(&self, line: &str) {
            self.lines.borrow_mut().push(line.to_owned());
        }

        fn install(&self, request: Install) -> Result<Option<u32>, InstallError> {
            if request.slot >= self.slot_limit.get() {
                return Err(InstallError::BadSlot(request.slot));
            }
            self.installs.borrow_mut().push(request);
            let saved = self.next_saved.get();
            self.next_saved.set(saved + 1);
            Ok((!request.replaces).then_some(saved))
        }

        fn restore(&self, slot: u32, saved: u32) {
            self.restored.borrow_mut().push((slot, saved));
        }

        fn pressure(&self, bytes: f64) -> bool {
            self.pressured.borrow_mut().push(bytes);
            self.pressure_works.get()
        }
    }

    fn rig() -> JitHost<Rig> {
        let engine = Rig::default();
        engine.table.set(true);
        engine.memory.set(1 << 16);
        engine.slot_limit.set(100);
        engine.pressure_works.set(true);
        JitHost::new(engine)
    }

    #[test]
    fn capabilities_follow_the_table_the_memory_the_vector_and_tail_call_support_and_ask_the_engine_once() {
        let jit = rig();
        jit.engine().shared.set(true);
        jit.engine().simd.set(true);
        jit.engine().tail.set(true);
        let all = CAP_AVAILABLE | CAP_MEMORY32 | CAP_TABLE | CAP_SHARED | CAP_SIMD | CAP_TAIL;
        assert_eq!(jit.capabilities(), all);
        assert_eq!(jit.capabilities(), all);
        assert_eq!(jit.engine().simd_asked.get(), 1);
        assert_eq!(jit.engine().tail_asked.get(), 1);
        jit.engine().table.set(false);
        assert_eq!(jit.capabilities(), 0);
        assert!(jit.engine().lines.borrow()[0].contains("does not export __indirect_function_table"));
    }

    #[test]
    fn an_engine_that_cannot_tail_call_gets_no_tail_bit_and_so_no_chaining() {
        let jit = rig();
        assert_eq!(jit.capabilities(), CAP_AVAILABLE | CAP_MEMORY32 | CAP_TABLE);
        assert_eq!(jit.capabilities() & CAP_TAIL, 0);
    }

    #[test]
    fn a_compile_installs_the_block_and_remembers_what_the_slot_held() {
        let jit = rig();
        assert_eq!(jit.compile(16, 64, 3, WARM_FLAG), COMPILED);
        let request = jit.engine().installs.borrow()[0];
        assert_eq!(request, Install { pointer: 16, length: 64, slot: 3, warm: true, replaces: false });
        jit.free(3);
        assert_eq!(*jit.engine().restored.borrow(), [(3, 0)]);
    }

    #[test]
    fn a_registration_remembers_the_cpu_list_installs_nothing_and_unlocks_the_counters() {
        const LIST: u64 = 64;
        let jit = rig();
        assert!(jit.counters(|_| Some(0)).is_none());
        assert_eq!(jit.compile(LIST, 0, 0, REGISTER_FLAG), COMPILED);
        assert!(jit.engine().installs.borrow().is_empty());
        assert_eq!(jit.counters(|_| Some(0)).map(|snapshot| snapshot.cpus), Some(0));
    }

    #[test]
    fn a_second_compile_into_a_slot_keeps_the_first_original() {
        let jit = rig();
        jit.compile(0, 8, 2, 0);
        assert_eq!(jit.compile(0, 8, 2, 0), COMPILED);
        assert!(jit.engine().installs.borrow()[1].replaces);
        jit.free(2);
        assert_eq!(*jit.engine().restored.borrow(), [(2, 0)]);
    }

    #[test]
    fn a_range_outside_the_memory_a_zero_length_and_a_slot_below_the_first_are_refused_and_logged() {
        let jit = rig();
        assert_eq!(jit.compile(1 << 16, 8, 2, 0), REFUSED);
        assert_eq!(jit.compile(0, 0, 2, 0), REFUSED);
        assert_eq!(jit.compile(0, MAX_MODULE_BYTES + 1, 2, 0), REFUSED);
        assert_eq!(jit.compile(0, 8, 0, 0), REFUSED);
        assert_eq!(jit.compile(0, 8, 500, 0), REFUSED);
        let lines = jit.engine().lines.borrow();
        assert_eq!(lines[0], "[jit] compile into slot 2 failed: bad module range 65536+8");
        assert!(lines[3].ends_with("failed: bad slot 0"));
        assert!(lines[4].contains("bad slot 500"));
        assert!(jit.engine().installs.borrow().is_empty());
    }

    #[test]
    fn only_five_messages_are_logged_and_the_last_says_the_others_are_suppressed() {
        let jit = rig();
        for _ in 0..8 {
            jit.free(9);
        }
        let lines = jit.engine().lines.borrow();
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[0], "[jit] slot 9 does not contain a compiled block");
        assert!(lines[4].ends_with(" (further JIT messages suppressed)"));
    }

    #[test]
    fn many_freed_blocks_that_the_engine_has_not_collected_make_the_host_nudge_then_refuse() {
        let jit = rig();
        for slot in 1..=RETAINED_LIMIT_COUNT {
            let slot = u32::try_from(slot).unwrap();
            jit.engine().slot_limit.set(slot + 1);
            assert_eq!(jit.compile(0, 8, slot, 0), COMPILED);
            jit.free(slot);
        }
        assert!(!jit.engine().pressured.borrow().is_empty());
        assert_eq!(jit.compile(0, 8, 1, 0), REFUSED);
        assert_eq!(jit.compile(0, 8, 1, 0), REFUSED);
        let lines = jit.engine().lines.borrow();
        let refusals = lines.iter().filter(|line| line.contains("compilation paused")).count();
        assert_eq!(refusals, 1);
        drop(lines);
        for _ in 0..RETAINED_LIMIT_COUNT {
            jit.collected();
        }
        assert_eq!(jit.compile(0, 8, 1, 0), COMPILED);
    }

    #[test]
    fn a_nudge_that_cannot_allocate_halves_the_size_down_to_a_floor() {
        let jit = rig();
        jit.engine().pressure_works.set(false);
        for slot in 1..=RETAINED_NUDGE_COUNT + 40 {
            let slot = u32::try_from(slot).unwrap();
            jit.engine().slot_limit.set(slot + 1);
            jit.compile(0, 8, slot, 0);
            jit.free(slot);
        }
        let sizes = jit.engine().pressured.borrow().clone();
        assert_eq!(sizes[0], NUDGE_START_BYTES);
        assert_eq!(sizes[1], NUDGE_START_BYTES / NUDGE_GROWTH);
    }

    #[test]
    fn a_nudge_that_keeps_finding_nothing_collected_grows_after_the_patience_has_passed() {
        let jit = rig();
        let mut slot = 0;
        let mut fill = |count: u64| {
            for _ in 0..count {
                slot += 1;
                jit.engine().slot_limit.set(slot + 1);
                jit.compile(0, 8, slot, 0);
                jit.free(slot);
            }
        };
        fill(RETAINED_NUDGE_COUNT + 2);
        jit.engine().now.set(NUDGE_PATIENCE_MS + 1.0);
        fill(1);
        jit.engine().now.set(3.0 * NUDGE_PATIENCE_MS);
        fill(1);
        let sizes = jit.engine().pressured.borrow().clone();
        assert!(sizes.last().copied().unwrap() > NUDGE_START_BYTES);
    }
}
