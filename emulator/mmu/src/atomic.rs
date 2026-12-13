use core::hint::spin_loop;
use core::sync::atomic::{AtomicU32, Ordering};

use kwemu_state::hart::SHARED_MEMORY;

use crate::access::{read_width, write_width};
use crate::host::{Host, Rmw, Scalar};
use crate::walk::{Mmu, PageFault};

const BYTE: u64 = 1;
const HALF: u64 = 2;
const WORD: u64 = 4;
const QUAD: u64 = 16;
const HALF_OFFSET: u64 = 8;
const LOCK_FREE: u32 = 0;
const LOCK_HELD: u32 = 1;
const BITS_PER_BYTE: u64 = 8;
const WORD_BITS: u64 = u64::BITS as u64;
const LOCK_ORDER: Ordering = Ordering::SeqCst;
const LOCK_FAILURE_ORDER: Ordering = Ordering::Relaxed;

static PAIR_LOCK: AtomicU32 = AtomicU32::new(LOCK_FREE);

#[derive(Debug)]
struct PairLock;

impl PairLock {
    fn acquire() -> Self {
        while PAIR_LOCK.compare_exchange_weak(LOCK_FREE, LOCK_HELD, LOCK_ORDER, LOCK_FAILURE_ORDER).is_err() {
            spin_loop();
        }
        Self
    }
}

impl Drop for PairLock {
    fn drop(&mut self) {
        PAIR_LOCK.store(LOCK_FREE, LOCK_ORDER);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtomicOp {
    Add,
    Clear,
    Xor,
    Set,
    SignedMax,
    SignedMin,
    UnsignedMax,
    UnsignedMin,
    Swap,
}

const fn mask_of(bytes: u64) -> u64 {
    if bytes >= WORD_BITS / BITS_PER_BYTE { u64::MAX } else { (1_u64 << (bytes * BITS_PER_BYTE)) - 1 }
}

const fn signed(value: u64, bytes: u64) -> i64 {
    let shift = WORD_BITS - bytes * BITS_PER_BYTE;
    i64::from_ne_bytes((value << shift).to_ne_bytes()) >> shift
}

impl AtomicOp {
    #[must_use]
    pub const fn apply(self, old: u64, operand: u64, bytes: u64) -> u64 {
        let mask = mask_of(bytes);
        let (old, operand) = (old & mask, operand & mask);
        let result = match self {
            Self::Add => old.wrapping_add(operand),
            Self::Clear => old & !operand,
            Self::Xor => old ^ operand,
            Self::Set => old | operand,
            Self::SignedMax => {
                if signed(old, bytes) > signed(operand, bytes) {
                    old
                } else {
                    operand
                }
            }
            Self::SignedMin => {
                if signed(old, bytes) < signed(operand, bytes) {
                    old
                } else {
                    operand
                }
            }
            Self::UnsignedMax => {
                if old > operand {
                    old
                } else {
                    operand
                }
            }
            Self::UnsignedMin => {
                if old < operand {
                    old
                } else {
                    operand
                }
            }
            Self::Swap => operand,
        };
        result & mask
    }

    const fn primitive(self, operand: u64) -> Option<(Rmw, u64)> {
        match self {
            Self::Add => Some((Rmw::Add, operand)),
            Self::Clear => Some((Rmw::And, !operand)),
            Self::Xor => Some((Rmw::Xor, operand)),
            Self::Set => Some((Rmw::Or, operand)),
            Self::Swap => Some((Rmw::Swap, operand)),
            Self::SignedMax | Self::SignedMin | Self::UnsignedMax | Self::UnsignedMin => None,
        }
    }
}

fn atomic_load_width<H: Host>(host: &H, addr: u64, bytes: u64) -> u64 {
    match bytes {
        BYTE => u64::from(host.atomic_load::<u8>(addr)),
        HALF => u64::from(host.atomic_load::<u16>(addr)),
        WORD => u64::from(host.atomic_load::<u32>(addr)),
        _ => host.atomic_load::<u64>(addr),
    }
}

fn atomic_store_width<H: Host>(host: &mut H, addr: u64, bytes: u64, value: u64) {
    match bytes {
        BYTE => host.atomic_store(addr, u8::narrow(value)),
        HALF => host.atomic_store(addr, u16::narrow(value)),
        WORD => host.atomic_store(addr, u32::narrow(value)),
        _ => host.atomic_store(addr, value),
    }
}

fn atomic_rmw_width<H: Host>(host: &mut H, addr: u64, bytes: u64, operation: Rmw, operand: u64) -> u64 {
    match bytes {
        BYTE => u64::from(host.atomic_rmw(addr, operation, u8::narrow(operand))),
        HALF => u64::from(host.atomic_rmw(addr, operation, u16::narrow(operand))),
        WORD => u64::from(host.atomic_rmw(addr, operation, u32::narrow(operand))),
        _ => host.atomic_rmw(addr, operation, operand),
    }
}

fn atomic_cas_width<H: Host>(host: &mut H, addr: u64, bytes: u64, expected: u64, new: u64) -> u64 {
    match bytes {
        BYTE => u64::from(host.atomic_compare_exchange(addr, u8::narrow(expected), u8::narrow(new))),
        HALF => u64::from(host.atomic_compare_exchange(addr, u16::narrow(expected), u16::narrow(new))),
        WORD => u64::from(host.atomic_compare_exchange(addr, u32::narrow(expected), u32::narrow(new))),
        _ => host.atomic_compare_exchange(addr, expected, new),
    }
}

impl<H: Host> Mmu<'_, H> {
    pub fn load_atomic(&mut self, va: u64, bytes: u64) -> Result<u64, PageFault> {
        if !SHARED_MEMORY {
            return self.load_bytes(va, bytes);
        }
        let host = self.read_host(va)?;
        Ok(atomic_load_width(self.host, host, bytes))
    }

    pub fn store_atomic(&mut self, va: u64, bytes: u64, value: u64) -> Result<(), PageFault> {
        if !SHARED_MEMORY {
            return self.store_bytes(va, bytes, value).map(drop);
        }
        let host = self.write_host(va, bytes)?;
        atomic_store_width(self.host, host, bytes, value);
        Ok(())
    }

    fn rmw_shared(&mut self, host: u64, bytes: u64, operation: AtomicOp, operand: u64) -> u64 {
        if let Some((primitive, value)) = operation.primitive(operand) {
            return atomic_rmw_width(self.host, host, bytes, primitive, value);
        }
        let mut old = atomic_load_width(self.host, host, bytes);
        loop {
            let new = operation.apply(old, operand, bytes);
            let seen = atomic_cas_width(self.host, host, bytes, old, new);
            if seen == old {
                return old;
            }
            old = seen;
        }
    }

    pub fn read_modify_write(
        &mut self,
        va: u64,
        bytes: u64,
        operation: AtomicOp,
        operand: u64,
    ) -> Result<u64, PageFault> {
        let host = self.write_host(va, bytes)?;
        if SHARED_MEMORY {
            return Ok(self.rmw_shared(host, bytes, operation, operand));
        }
        let old = read_width(self.host, host, bytes);
        write_width(self.host, host, bytes, operation.apply(old, operand, bytes));
        Ok(old)
    }

    pub fn compare_exchange(
        &mut self,
        va: u64,
        bytes: u64,
        expected: u64,
        new: u64,
    ) -> Result<u64, PageFault> {
        let host = self.write_host(va, bytes)?;
        if SHARED_MEMORY {
            return Ok(atomic_cas_width(self.host, host, bytes, expected, new));
        }
        let old = read_width(self.host, host, bytes);
        if old == expected & mask_of(bytes) {
            write_width(self.host, host, bytes, new);
        }
        Ok(old)
    }

    fn compare_exchange_pair_shared(
        &mut self,
        host: u64,
        expected: (u64, u64),
        new: (u64, u64),
    ) -> (u64, u64) {
        let _lock = PairLock::acquire();
        let high = host.wrapping_add(HALF_OFFSET);
        let old = (self.host.atomic_load::<u64>(host), self.host.atomic_load::<u64>(high));
        if old != expected {
            return old;
        }
        let low_now = self.host.atomic_compare_exchange(host, expected.0, new.0);
        if low_now != expected.0 {
            return (low_now, old.1);
        }
        let high_now = self.host.atomic_compare_exchange(high, expected.1, new.1);
        if high_now != expected.1 {
            self.host.atomic_compare_exchange(host, new.0, expected.0);
            return (expected.0, high_now);
        }
        expected
    }

    pub fn compare_exchange_pair(
        &mut self,
        va: u64,
        expected: (u64, u64),
        new: (u64, u64),
    ) -> Result<(u64, u64), PageFault> {
        let host = self.write_host(va, QUAD)?;
        if SHARED_MEMORY {
            return Ok(self.compare_exchange_pair_shared(host, expected, new));
        }
        let old = (self.host.read::<u64>(host), self.host.read::<u64>(host.wrapping_add(HALF_OFFSET)));
        if old == expected {
            self.host.write(host, new.0);
            self.host.write(host.wrapping_add(HALF_OFFSET), new.1);
        }
        Ok(old)
    }
}
