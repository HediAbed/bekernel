use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

use crate::abi::GuestMemory;

pub use host_core::{IPI_STOP, IRQ_BLOCK, IRQ_INPUT, IRQ_NET, IRQ_VIRTIO, IRQ_VSOCK};
const SHARED_RECHECK: Duration = Duration::from_millis(2);

#[derive(Debug)]
struct IrqWord {
    guest: GuestMemory,
    address: u64,
}

#[derive(Debug)]
struct Sleeper {
    awake: Mutex<bool>,
    changed: Condvar,
}

#[derive(Debug)]
pub struct Interrupts {
    pending: AtomicU32,
    attention: AtomicBool,
    word: OnceLock<IrqWord>,
    sleeper: Sleeper,
}

impl Default for Interrupts {
    fn default() -> Self {
        Self {
            pending: AtomicU32::new(0),
            attention: AtomicBool::new(false),
            word: OnceLock::new(),
            sleeper: Sleeper { awake: Mutex::new(false), changed: Condvar::new() },
        }
    }
}

impl Interrupts {
    pub fn attach(&self, guest: GuestMemory, address: u64) {
        let _ = self.word.set(IrqWord { guest, address });
        self.wake();
    }

    fn shared_word(&self) -> Option<&IrqWord> {
        self.word.get().filter(|word| word.guest.shared().is_some())
    }

    fn notify_word(word: &IrqWord) {
        if let Some(memory) = word.guest.shared() {
            let _ = memory.atomic_notify(word.address, u32::MAX);
        }
    }

    fn or_into_word(word: &IrqWord, bits: u32) {
        if let Ok(cell) = word.guest.word(word.address) {
            cell.fetch_or(bits, Ordering::SeqCst);
        }
        Self::notify_word(word);
    }

    pub fn raise_bits(&self, bits: u32) {
        if let Some(word) = self.shared_word() {
            Self::or_into_word(word, bits);
        } else {
            self.pending.fetch_or(bits, Ordering::SeqCst);
            self.wake();
        }
    }

    pub fn raise(&self, line: u32) {
        self.raise_bits(1 << line);
    }

    pub fn wake(&self) {
        self.attention.store(true, Ordering::SeqCst);
        if let Some(word) = self.shared_word() {
            Self::notify_word(word);
        } else {
            let mut awake = self.sleeper.awake.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            *awake = true;
            self.sleeper.changed.notify_all();
        }
    }

    pub fn deliver(&self) -> bool {
        let Some(word) = self.word.get() else { return false };
        let bits = self.pending.swap(0, Ordering::SeqCst);
        if bits != 0 {
            Self::or_into_word(word, bits);
        }
        bits != 0
    }

    #[must_use]
    pub fn word_is_raised(&self) -> bool {
        self.shared_word()
            .and_then(|word| word.guest.word(word.address).ok())
            .is_some_and(|cell| cell.load(Ordering::SeqCst) != 0)
    }

    #[must_use]
    pub fn attention_pending(&self) -> bool {
        self.attention.load(Ordering::SeqCst)
    }

    pub fn take_attention(&self) -> bool {
        self.attention.swap(false, Ordering::SeqCst)
    }

    pub fn idle(&self, timeout: Duration) {
        if self.attention.load(Ordering::SeqCst) {
            return;
        }
        match self.shared_word() {
            Some(word) => Self::idle_on_word(word, timeout),
            None => self.idle_on_sleeper(timeout),
        }
    }

    fn idle_on_word(word: &IrqWord, timeout: Duration) {
        let Some(memory) = word.guest.shared() else { return };
        let _ = memory.atomic_wait32(word.address, 0, Some(timeout.min(SHARED_RECHECK)));
    }

    fn idle_on_sleeper(&self, timeout: Duration) {
        let guard = self.sleeper.awake.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (mut awake, _) = self
            .sleeper
            .changed
            .wait_timeout_while(guard, timeout, |awake| !*awake)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *awake = false;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::thread;
    use std::time::Instant;

    use super::*;

    const WAIT: Duration = Duration::from_secs(30);
    const SLEEP_BEFORE_WAKE: Duration = Duration::from_millis(50);

    #[test]
    fn a_wake_from_another_thread_ends_an_idle_wait_long_before_its_timeout() {
        let interrupts = Arc::new(Interrupts::default());
        let waker = interrupts.clone();
        let started = Instant::now();
        let handle = thread::spawn(move || {
            thread::sleep(SLEEP_BEFORE_WAKE);
            waker.wake();
        });
        interrupts.idle(WAIT);
        handle.join().unwrap();
        assert!(started.elapsed() < WAIT / 2);
        assert!(interrupts.take_attention());
        assert!(!interrupts.take_attention());
    }

    #[test]
    fn an_idle_wait_returns_at_once_when_attention_is_already_requested() {
        let interrupts = Interrupts::default();
        interrupts.wake();
        let started = Instant::now();
        interrupts.idle(WAIT);
        assert!(started.elapsed() < WAIT / 2);
    }

    #[test]
    fn bits_raised_before_the_word_is_known_wait_for_delivery() {
        let interrupts = Interrupts::default();
        interrupts.raise(IRQ_BLOCK);
        interrupts.deliver();
        assert_eq!(interrupts.pending.load(Ordering::SeqCst), 1 << IRQ_BLOCK);
    }

    fn shared_rig() -> (Arc<Interrupts>, wasmtime::SharedMemory) {
        let engine = crate::engine::new_engine().unwrap();
        let memory =
            wasmtime::SharedMemory::new(&engine, wasmtime::MemoryType::shared(1, 1).unwrap()).unwrap();
        let interrupts = Arc::new(Interrupts::default());
        interrupts.attach(GuestMemory::of_shared(&memory).unwrap(), 0);
        interrupts.take_attention();
        (interrupts, memory)
    }

    fn first_word(memory: &wasmtime::SharedMemory) -> u32 {
        GuestMemory::of_shared(memory).unwrap().word(0).unwrap().load(Ordering::SeqCst)
    }

    #[test]
    fn a_wake_in_shared_memory_ends_the_idle_wait_without_raising_any_interrupt_line() {
        let (interrupts, memory) = shared_rig();
        let waker = interrupts.clone();
        let handle = thread::spawn(move || {
            thread::sleep(SLEEP_BEFORE_WAKE);
            waker.wake();
        });
        let started = Instant::now();
        while !interrupts.attention_pending() {
            interrupts.idle(WAIT);
        }
        handle.join().unwrap();
        assert!(started.elapsed() < WAIT / 2);
        assert_eq!(first_word(&memory), 0);
    }

    #[test]
    fn raising_a_line_in_shared_memory_sets_its_bit_and_leaves_the_others_alone() {
        let (interrupts, memory) = shared_rig();
        interrupts.raise(IRQ_NET);
        interrupts.raise(IRQ_VIRTIO);
        assert_eq!(first_word(&memory), (1 << IRQ_NET) | (1 << IRQ_VIRTIO));
        assert!(interrupts.word_is_raised());
    }
}
