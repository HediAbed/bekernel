#![expect(clippy::inline_always)]

use core::sync::atomic::{AtomicU64, Ordering};

use kwemu_mmu::{Cpu, Host, Mmu};

use crate::guest::Guest;

pub const MULTI_CPU: bool = cfg!(feature = "multi-cpu");
const EPOCH_ALIGN: usize = 128;
const EPOCH_PADDING: usize = EPOCH_ALIGN - size_of::<u64>();

#[derive(Debug)]
#[repr(C, align(128))]
pub struct EpochCell {
    value: AtomicU64,
    padding: [u8; EPOCH_PADDING],
}

impl EpochCell {
    #[must_use]
    pub const fn new() -> Self {
        Self { value: AtomicU64::new(0), padding: [0; EPOCH_PADDING] }
    }

    #[must_use]
    pub fn bump(&self) -> u64 {
        self.value.fetch_add(1, Ordering::SeqCst)
    }

    #[must_use]
    pub fn address(&self) -> u64 {
        core::ptr::from_ref(self).addr() as u64
    }
}

impl Default for EpochCell {
    fn default() -> Self {
        Self::new()
    }
}

pub fn ic_ivau<H: Host>(epoch: &EpochCell, host: &mut H, cpu: &mut Cpu, va: u64) {
    if cpu.tail.a64.epoch_pointer != 0 {
        let old = epoch.bump();
        if old == cpu.tail.a64.seen_epoch {
            cpu.tail.a64.seen_epoch = old.wrapping_add(1);
        }
    }
    Mmu::of(cpu, host).ic_invalidate(va);
}

#[inline(always)]
pub fn epoch_check<G: Guest>(guest: &mut G, cpu: &mut Cpu) -> bool {
    if !MULTI_CPU {
        return false;
    }
    let epoch = guest.read_epoch(guest.epoch_address());
    if epoch == cpu.tail.a64.seen_epoch {
        return false;
    }
    cpu.tail.a64.seen_epoch = epoch;
    guest.retire_all(cpu);
    true
}

#[inline(always)]
pub fn interrupt_pending<G: Guest>(guest: &G, irq: u64) -> bool {
    irq != 0 && guest.read_irq(irq) != 0
}

#[inline(always)]
pub fn quiet<G: Guest>(guest: &mut G, cpu: &mut Cpu) -> bool {
    if interrupt_pending(guest, cpu.head.irq_pending) {
        return false;
    }
    !epoch_check(guest, cpu)
}
