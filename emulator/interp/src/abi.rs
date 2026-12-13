#![allow(unsafe_code)]

mod cursor {
    #![expect(clippy::inline_always)]

    use core::mem::size_of;
    #[cfg(feature = "invariants")]
    use core::ops::Range;
    use core::ptr;

    use kwemu_mmu::types::OP_SLOTS;
    use kwemu_mmu::{OpArena, Slot};

    const SLOT_BYTES: usize = size_of::<Slot>();
    const IMMEDIATE_OFFSET: usize = size_of::<u64>();
    #[cfg(feature = "invariants")]
    const WORD_BYTES: usize = size_of::<u64>();

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct OpCursor {
        address: usize,
        #[cfg(feature = "invariants")]
        arena: (usize, usize),
    }

    impl OpCursor {
        #[inline(always)]
        #[must_use]
        pub fn at(arena: &OpArena, index: usize) -> Self {
            assert!(index < OP_SLOTS);
            let slots = arena.slots.as_ptr_range();
            let start = slots.start.expose_provenance();
            let address = start.wrapping_add(index.wrapping_mul(SLOT_BYTES));
            Self {
                address,
                #[cfg(feature = "invariants")]
                arena: (start, slots.end.expose_provenance()),
            }
        }

        #[cfg(feature = "invariants")]
        fn arena(self) -> Range<usize> {
            self.arena.0..self.arena.1
        }

        #[inline(always)]
        fn read(self, offset: usize) -> u64 {
            let address = self.address.wrapping_add(offset);
            #[cfg(feature = "invariants")]
            assert!(
                self.arena().contains(&address) && self.arena().contains(&(address + WORD_BYTES - 1)),
                "op cursor outside the op arena"
            );
            unsafe { ptr::with_exposed_provenance::<u64>(address).read() }
        }

        #[inline(always)]
        #[must_use]
        pub fn word(self) -> u64 {
            self.read(0)
        }

        #[inline(always)]
        #[must_use]
        pub fn immediate(self) -> u64 {
            self.read(IMMEDIATE_OFFSET)
        }

        #[inline(always)]
        pub const fn advance(&mut self) {
            self.address = self.address.wrapping_add(SLOT_BYTES);
        }

        #[inline(always)]
        #[must_use]
        pub const fn distance_from(self, start: Self) -> usize {
            self.address.wrapping_sub(start.address) / SLOT_BYTES
        }

        #[cfg(feature = "invariants")]
        #[must_use]
        pub fn slot_index(self) -> usize {
            (self.address - self.arena.0) / SLOT_BYTES
        }
    }
}

pub use cursor::OpCursor;

#[cfg(feature = "kernel")]
#[expect(clippy::cast_possible_truncation, reason = "the emulator runs where an address is a pointer")]
const fn index_of(value: u64) -> usize {
    value as usize
}

#[cfg(feature = "kernel")]
mod epoch {
    use crate::coherence::EpochCell;

    #[unsafe(no_mangle)]
    pub(super) static KW_RS_CODE_EPOCH: EpochCell = EpochCell::new();
}

#[cfg(feature = "kernel")]
#[must_use]
pub fn code_epoch() -> &'static crate::coherence::EpochCell {
    &epoch::KW_RS_CODE_EPOCH
}

#[cfg(feature = "kernel")]
pub(crate) type Policy = kwemu_jit::abi::RustJit;

#[cfg(feature = "kernel")]
mod guest {
    use super::epoch::KW_RS_CODE_EPOCH;
    use super::{Policy, index_of};

    use kwemu_exec::Completion;
    use kwemu_mmu::abi::LinearMemory;
    use kwemu_mmu::table::lookup_slow;
    use kwemu_mmu::{Cpu, Host, LookupError, Mmu, Rmw, Scalar};
    use kwemu_state::Registers;

    use crate::block::A64Blocks;
    use crate::bridge::exec_word;
    use crate::coherence::EpochCell;
    use crate::generic::jit_generic;
    use crate::guest::{Guest, STORE_FAULT, StoreValues};
    use crate::memory::{PAIR_LANES, QUAD_PAIR_LANES};
    use crate::pass::Cx;

    const WORD_STRIDE: u64 = 4;
    const PAIR_COUNT: u64 = PAIR_LANES as u64;

    #[derive(Clone, Copy, Debug, Default)]
    pub struct LinearGuest;

    impl Host for LinearGuest {
        #[inline]
        fn read<T: Scalar>(&self, addr: u64) -> T {
            LinearMemory.read::<T>(addr)
        }

        #[inline]
        fn write<T: Scalar>(&mut self, addr: u64, value: T) {
            LinearMemory.write::<T>(addr, value);
        }

        #[inline]
        fn read_irq(&self, addr: u64) -> u32 {
            LinearMemory.read_irq(addr)
        }

        #[inline]
        fn read_epoch(&self, addr: u64) -> u64 {
            LinearMemory.read_epoch(addr)
        }

        fn atomic_load<T: Scalar>(&self, addr: u64) -> T {
            LinearMemory.atomic_load::<T>(addr)
        }

        fn atomic_store<T: Scalar>(&mut self, addr: u64, value: T) {
            LinearMemory.atomic_store::<T>(addr, value);
        }

        fn atomic_rmw<T: Scalar>(&mut self, addr: u64, operation: Rmw, operand: T) -> T {
            LinearMemory.atomic_rmw::<T>(addr, operation, operand)
        }

        fn atomic_compare_exchange<T: Scalar>(&mut self, addr: u64, expected: T, new: T) -> T {
            LinearMemory.atomic_compare_exchange::<T>(addr, expected, new)
        }
    }

    const fn lanes_of(stride: u64, count: u64) -> (u64, usize) {
        if stride == WORD_STRIDE || count == PAIR_COUNT {
            (stride, PAIR_LANES)
        } else {
            (stride, QUAD_PAIR_LANES)
        }
    }

    impl Guest for LinearGuest {
        fn epoch_cell(&self) -> &EpochCell {
            &KW_RS_CODE_EPOCH
        }

        #[inline(never)]
        fn load_slow(&mut self, cpu: &mut Cpu, va: u64, bytes: u64) -> u64 {
            if let Ok(value) = Mmu::of(cpu, &mut LinearMemory).load_slow(va, bytes) {
                return value;
            }
            cpu.tail.a64.fault = 1;
            0
        }

        #[inline(never)]
        fn store_slow(&mut self, cpu: &mut Cpu, va: u64, bytes: u64, value: u64) -> u32 {
            match Mmu::of(cpu, &mut LinearMemory).store_slow(va, bytes, value) {
                Ok(()) => u32::from(cpu.front.smc != 0),
                Err(_) => STORE_FAULT,
            }
        }

        #[inline(never)]
        fn store_n_slow(
            &mut self,
            cpu: &mut Cpu,
            va: u64,
            stride: u64,
            values: StoreValues,
            count: u64,
        ) -> u32 {
            let (lane_bytes, lanes) = lanes_of(stride, count);
            match Mmu::of(cpu, &mut LinearMemory).store_lanes(va, lane_bytes, &values[..lanes]) {
                Ok(hit_code) => u32::from(hit_code),
                Err(_) => STORE_FAULT,
            }
        }

        fn retire_all(&mut self, cpu: &mut Cpu) {
            cpu.retire_all();
        }

        fn exec(&mut self, cpu: &mut Cpu, regs: &mut Registers, word: u32) -> Completion {
            exec_word(&KW_RS_CODE_EPOCH, &mut LinearMemory, cpu, regs, word)
        }

        fn lookup_slow(&mut self, cpu: &mut Cpu, pc: u64) -> Result<usize, LookupError> {
            lookup_slow::<Self, A64Blocks, Policy>(&mut LinearGuest, &mut Policy::default(), cpu, pc)
        }

        fn fetch(&mut self, cpu: &mut Cpu, address: u64) -> Option<u32> {
            Mmu::of(cpu, &mut LinearMemory).fetch(address).ok()
        }
    }

    #[unsafe(no_mangle)]
    extern "C" fn kw_rs_jit_generic(x: u64, cpu: u64, raw: u64, pc: u64) -> u64 {
        let regs = unsafe { &mut *(index_of(x) as *mut Registers) };
        let cpu = unsafe { &mut *(index_of(cpu) as *mut Cpu) };
        let mut guest = LinearGuest;
        let mut cx = Cx { regs, cpu, guest: &mut guest, end_pc: 0 };
        jit_generic(&mut cx, low_word_of(raw), pc)
    }

    const fn low_word_of(value: u64) -> u32 {
        kwemu_state::field::low_word(value)
    }
}

#[cfg(feature = "kernel")]
mod rust_jit {
    use core::{mem, ptr};

    use kwemu_jit::abi::{RustJit, pool_function};
    use kwemu_jit::policy::Jit;
    use kwemu_mmu::Cpu;
    use kwemu_state::Registers;

    use crate::jit::{JitPolicy, ModuleCall};

    type Module = extern "C" fn(u64, u64, u64, u64) -> u64;

    impl JitPolicy for RustJit {
        const ENABLED: bool = true;

        fn acquire(&mut self, cpu: &mut Cpu, block: usize) -> bool {
            Jit::acquire(self, cpu, block)
        }

        fn note_hot(&mut self, cpu: &mut Cpu, pool_entry: u32, block: usize) -> bool {
            Jit::note_hot(self, cpu, pool_entry, block)
        }

        fn chain_index(&self, cpu: &Cpu, pool_entry: u32) -> Option<u32> {
            Jit::chain_index(self, cpu, pool_entry)
        }

        fn call_module(&mut self, cpu: &mut Cpu, regs: &mut Registers, call: ModuleCall) -> u64 {
            let table_index = pool_function(call.pool_entry as usize);
            let module = unsafe { mem::transmute::<usize, Module>(table_index) };
            let x = ptr::from_mut(regs).expose_provenance() as u64;
            let cpu_address = ptr::from_mut(cpu).expose_provenance() as u64;
            module(x, cpu_address, call.irqp, call.jl)
        }
    }
}

#[cfg(feature = "kernel")]
pub use guest::LinearGuest;
