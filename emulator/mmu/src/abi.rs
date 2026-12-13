#![allow(unsafe_code)]

use core::sync::atomic::{AtomicU8, AtomicU16, AtomicU32, AtomicU64, Ordering};

use crate::host::{Host, Rmw, Scalar};

const ORDER: Ordering = Ordering::SeqCst;
const BYTE: usize = 1;
const HALF: usize = 2;
const WORD: usize = 4;

#[derive(Clone, Copy, Debug, Default)]
pub struct LinearMemory;

#[expect(clippy::cast_possible_truncation, reason = "the emulator runs where an address is a pointer")]
const fn pointer(addr: u64) -> usize {
    addr as usize
}

macro_rules! width_operations {
    ($module:ident, $atomic:ident, $integer:ty) => {
        mod $module {
            use super::{ORDER, Rmw, Scalar, pointer, $atomic};

            fn cell<'a>(addr: u64) -> &'a $atomic {
                unsafe { $atomic::from_ptr(pointer(addr) as *mut $integer) }
            }

            pub(super) fn load(addr: u64) -> u64 {
                u64::from(cell(addr).load(ORDER))
            }

            pub(super) fn store(addr: u64, value: u64) {
                cell(addr).store(<$integer>::narrow(value), ORDER);
            }

            pub(super) fn rmw(addr: u64, operation: Rmw, operand: u64) -> u64 {
                let cell = cell(addr);
                let value = <$integer>::narrow(operand);
                u64::from(match operation {
                    Rmw::Add => cell.fetch_add(value, ORDER),
                    Rmw::And => cell.fetch_and(value, ORDER),
                    Rmw::Or => cell.fetch_or(value, ORDER),
                    Rmw::Xor => cell.fetch_xor(value, ORDER),
                    Rmw::Swap => cell.swap(value, ORDER),
                })
            }

            pub(super) fn compare_exchange(addr: u64, expected: u64, new: u64) -> u64 {
                let result = cell(addr).compare_exchange(
                    <$integer>::narrow(expected),
                    <$integer>::narrow(new),
                    ORDER,
                    ORDER,
                );
                u64::from(match result {
                    Ok(seen) | Err(seen) => seen,
                })
            }
        }
    };
}

width_operations!(bytes_1, AtomicU8, u8);
width_operations!(bytes_2, AtomicU16, u16);
width_operations!(bytes_4, AtomicU32, u32);
width_operations!(bytes_8, AtomicU64, u64);

impl Host for LinearMemory {
    #[inline]
    fn read<T: Scalar>(&self, addr: u64) -> T {
        unsafe { core::ptr::read_unaligned(pointer(addr) as *const T) }
    }

    #[inline]
    fn write<T: Scalar>(&mut self, addr: u64, value: T) {
        unsafe { core::ptr::write_unaligned(pointer(addr) as *mut T, value) }
    }

    #[inline]
    fn read_irq(&self, addr: u64) -> u32 {
        unsafe { core::ptr::read_volatile(pointer(addr) as *const u32) }
    }

    #[inline]
    fn read_epoch(&self, addr: u64) -> u64 {
        unsafe { core::ptr::read_volatile(pointer(addr) as *const u64) }
    }

    fn atomic_load<T: Scalar>(&self, addr: u64) -> T {
        T::narrow(match T::BYTES {
            BYTE => bytes_1::load(addr),
            HALF => bytes_2::load(addr),
            WORD => bytes_4::load(addr),
            _ => bytes_8::load(addr),
        })
    }

    fn atomic_store<T: Scalar>(&mut self, addr: u64, value: T) {
        let value = value.widen();
        match T::BYTES {
            BYTE => bytes_1::store(addr, value),
            HALF => bytes_2::store(addr, value),
            WORD => bytes_4::store(addr, value),
            _ => bytes_8::store(addr, value),
        }
    }

    fn atomic_rmw<T: Scalar>(&mut self, addr: u64, operation: Rmw, operand: T) -> T {
        let operand = operand.widen();
        T::narrow(match T::BYTES {
            BYTE => bytes_1::rmw(addr, operation, operand),
            HALF => bytes_2::rmw(addr, operation, operand),
            WORD => bytes_4::rmw(addr, operation, operand),
            _ => bytes_8::rmw(addr, operation, operand),
        })
    }

    fn atomic_compare_exchange<T: Scalar>(&mut self, addr: u64, expected: T, new: T) -> T {
        let (expected, new) = (expected.widen(), new.widen());
        T::narrow(match T::BYTES {
            BYTE => bytes_1::compare_exchange(addr, expected, new),
            HALF => bytes_2::compare_exchange(addr, expected, new),
            WORD => bytes_4::compare_exchange(addr, expected, new),
            _ => bytes_8::compare_exchange(addr, expected, new),
        })
    }
}

#[cfg(any(test, feature = "testing"))]
#[must_use]
pub fn boxed_cpu() -> std::boxed::Box<crate::types::Cpu> {
    let mut cpu = unsafe { std::boxed::Box::<crate::types::Cpu>::new_zeroed().assume_init() };
    cpu.tail.chain.reset();
    cpu
}
