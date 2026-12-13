#![allow(unsafe_code)]

use core::mem::{align_of, size_of};
use core::slice;

use kwemu_decode::{Kind, Op};
use kwemu_mmu::abi::LinearMemory;
use kwemu_mmu::arena::OP_GONE;
use kwemu_mmu::counting::{COUNTING, count};
use kwemu_mmu::raw::raw_words_in;
use kwemu_mmu::types::{Block, MemFront, Slot};
use kwemu_mmu::walk::PAGE_MASK;
use kwemu_mmu::{Cpu, Host};
use kwemu_state::isa::Isa;
use kwemu_state::layout::values::MAX_MEMBERS;

use crate::control::INSTRUCTION_BYTES;
use crate::dispatch::Generics;
use crate::host::Emitted;
use crate::module::{CAP_AVAILABLE, CAP_SIMD, CAP_TABLE, Form, ModuleError, emit_module};
use crate::region::Member;

const KIND_MASK: u64 = 0xff;
const BL_MASK: u32 = 0xfc00_0000;
const BL_WORD: u32 = 0x9400_0000;
const BLR_MASK: u32 = 0xffff_fc1f;
const BLR_WORD: u32 = 0xd63f_0000;
const PRODUCTION_FORM: Form = Form::Absolute;
const RESULT_UNSUPPORTED: i64 = -1;
const RESULT_OVERFLOW: i64 = -2;
const RESULT_NO_RAW_WORDS: i64 = -4;

const _: () = {
    assert!(size_of::<Slot>() == size_of::<Op>());
    assert!(align_of::<Slot>() == align_of::<Op>());
};

fn valid_kind(slot: &Slot) -> bool {
    slot.lo & KIND_MASK <= Kind::Generic as u64
}

fn window<'a>(front: &MemFront, block: &Block, slots: &'a [Slot]) -> Option<&'a [Op]> {
    if block.op == OP_GONE {
        return None;
    }
    let first = front.op_index(u64::from(block.op));
    let slots = slots.get(first..first.checked_add(usize::from(block.n))?)?;
    if !slots.iter().all(valid_kind) {
        return None;
    }
    Some(unsafe { slice::from_raw_parts(slots.as_ptr().cast::<Op>(), slots.len()) })
}

#[must_use]
pub fn ops_of(cpu: &Cpu, index: usize) -> Option<&[Op]> {
    window(&cpu.front, cpu.block(index), &cpu.ops.slots)
}

fn follows_call(block: &Block) -> bool {
    if block.pc & PAGE_MASK == 0 {
        return true;
    }
    let previous: u32 = LinearMemory.read(block.host.wrapping_sub(INSTRUCTION_BYTES));
    previous & BL_MASK == BL_WORD || previous & BLR_MASK == BLR_WORD
}

fn member_of<'a>(front: &MemFront, blocks: &[Block], slots: &'a [Slot], index: u32) -> Option<Member<'a>> {
    let block = *blocks.get(usize::try_from(index).ok()?)?;
    let ops = window(front, &block, slots)?;
    let raw = raw_words_in(front, slots, &block).unwrap_or_default();
    Some(Member { index, block, ops, raw, after_call: follows_call(&block) })
}

#[must_use]
pub fn generics_for(caps: u32, isa: Isa, address: u64) -> Generics {
    Generics {
        table_ok: caps & CAP_AVAILABLE != 0 && caps & CAP_TABLE != 0,
        simd: caps & CAP_AVAILABLE != 0 && caps & CAP_SIMD != 0,
        address,
        isa,
    }
}

fn rust_emit(cpu: &mut Cpu, indices: &[u32], limit: &mut usize, (form, address): (Form, u64)) -> i64 {
    let Cpu { front, table, ops, tail, .. } = cpu;
    let mut members = [Member::empty(); MAX_MEMBERS];
    for (cell, index) in members.iter_mut().zip(indices) {
        match member_of(front, &table.blocks, &ops.slots, *index) {
            Some(member) => *cell = member,
            None => return RESULT_UNSUPPORTED,
        }
    }
    let Some(live) = members.get(..indices.len()) else {
        return RESULT_UNSUPPORTED;
    };
    let caps = tail.jit.caps;
    let generics = generics_for(caps, Isa(tail.a64.isa), address);
    match emit_module(&mut tail.jit.buf, caps, generics, live, form, limit) {
        Ok(emitted) => {
            if COUNTING {
                let counters = &mut tail.counters;
                count(&mut counters.mem_checks, u64::from(emitted.checks));
                count(&mut counters.mem_shared, u64::from(emitted.shared));
                count(&mut counters.hops_direct, u64::from(emitted.direct_hops));
                count(&mut counters.hops_dispatched, u64::from(emitted.dispatched_hops));
            }
            i64::try_from(emitted.length).unwrap_or(RESULT_UNSUPPORTED)
        }
        Err(ModuleError::Unsupported) => RESULT_UNSUPPORTED,
        Err(ModuleError::Overflow) => RESULT_OVERFLOW,
        Err(ModuleError::NoRawWords) => RESULT_NO_RAW_WORDS,
    }
}

fn emitted_of(result: i64) -> Emitted {
    match usize::try_from(result) {
        Ok(length) => Emitted::Module(length),
        Err(_) if result == RESULT_OVERFLOW => Emitted::Overflow,
        Err(_) => Emitted::Unsupported,
    }
}

pub fn emit_indices(cpu: &mut Cpu, indices: &[u32], limit: &mut usize, generic_address: u64) -> Emitted {
    let rust = rust_emit(cpu, indices, limit, (PRODUCTION_FORM, generic_address));
    let result = if rust == RESULT_NO_RAW_WORDS {
        rust_emit(cpu, indices, limit, (Form::Absolute, generic_address))
    } else {
        rust
    };
    emitted_of(result)
}

#[cfg(feature = "kernel")]
pub use stubs::function as pool_function;
#[cfg(feature = "kernel")]
pub use wasm::{RustJit, WasmPlatform};

#[cfg(any(feature = "kernel", test))]
mod stubs {
    use core::ptr;

    use kwemu_mmu::heat::RESULT_LEFT_SHIFT;
    use kwemu_mmu::types::POOL_ENTRIES;
    use kwemu_state::layout::production::cpu::offset::PRIV;
    use kwemu_state::layout::production::cpu_private::offset::JIT;
    use kwemu_state::layout::production::jit_state::offset::LAST_STUB;

    use crate::pool::POOL_MASK;

    const LAST_STUB_OFFSET: usize = PRIV + JIT + LAST_STUB;

    pub(super) type Stub = extern "C" fn(u64, usize, u64, u64) -> u64;

    extern "C" fn stub<const ENTRY: u32>(_x: u64, cpu: usize, _irqp: u64, jl: u64) -> u64 {
        let address = cpu.wrapping_add(LAST_STUB_OFFSET);
        unsafe { ptr::with_exposed_provenance_mut::<u32>(address).write_volatile(ENTRY) };
        jl << RESULT_LEFT_SHIFT
    }

    const fn entry_of(bits: &[bool]) -> u32 {
        let mut entry = 0;
        let mut position = 0;
        while position < bits.len() {
            entry = if bits[position] { (entry << 1) | 1 } else { entry << 1 };
            position += 1;
        }
        entry
    }

    macro_rules! stub_array {
        (; $([$($bit:tt),*])*) => {
            [$(stub::<{ entry_of(&[$($bit),*]) }>),*]
        };
    }

    macro_rules! double {
        ($next:ident $($rest:ident)*; $([$($bit:tt),*])*) => {
            $next!($($rest)*; $([$($bit,)* false] [$($bit,)* true])*)
        };
    }

    static POOL: [Stub; POOL_ENTRIES] =
        double!(double double double double double double double double double stub_array; []);

    #[must_use]
    pub fn function(entry: usize) -> usize {
        POOL[entry & POOL_MASK] as usize
    }
}

#[cfg(test)]
mod stub_tests {
    use core::mem::transmute;

    use kwemu_mmu::abi::boxed_cpu;
    use kwemu_mmu::heat::RESULT_LEFT_SHIFT;
    use kwemu_mmu::types::POOL_ENTRIES;

    use super::stubs::{Stub, function};

    const BUDGET: u64 = 0x1234;

    fn call(entry: usize, cpu: usize) -> u64 {
        let stub = unsafe { transmute::<usize, Stub>(function(entry)) };
        stub(1, cpu, 2, BUDGET)
    }

    #[test]
    fn every_stub_records_its_own_entry_and_hands_back_at_op_zero() {
        let mut cpu = boxed_cpu();
        let address = core::ptr::from_mut(&mut *cpu).expose_provenance();
        for entry in 0..POOL_ENTRIES {
            cpu.tail.jit.last_stub = u32::MAX;
            assert_eq!(call(entry, address), BUDGET << RESULT_LEFT_SHIFT);
            assert_eq!(cpu.tail.jit.last_stub as usize, entry);
        }
    }

    #[test]
    fn the_stubs_are_distinct_functions() {
        let mut addresses: std::vec::Vec<usize> = (0..POOL_ENTRIES).map(function).collect();
        addresses.sort_unstable();
        addresses.dedup();
        assert_eq!(addresses.len(), POOL_ENTRIES);
    }

    #[test]
    fn an_entry_past_the_pool_wraps_to_the_same_stub() {
        assert_eq!(function(POOL_ENTRIES), function(0));
    }
}

#[cfg(feature = "kernel")]
mod wasm {
    use core::ptr;
    use core::sync::atomic::{AtomicU64, Ordering};

    use kwemu_mmu::abi::LinearMemory;
    use kwemu_mmu::{Cpu, Host};
    use kwemu_state::isa::Isa;

    use super::stubs::function as pool_function;
    use super::{emit_indices, generics_for};
    use crate::dispatch::Generics;
    use crate::host::{COMPILE_REGISTER, Emitted, Platform};
    use crate::policy::Jit;

    const NO_CPU: u64 = 0;
    const NO_MODULE: usize = 0;
    const NO_SLOT: u32 = 0;
    static CPU_LIST: AtomicU64 = AtomicU64::new(NO_CPU);

    fn linked(cpu: u64) -> bool {
        let mut at = CPU_LIST.load(Ordering::Acquire);
        while at != NO_CPU {
            if at == cpu {
                return true;
            }
            let cpu = ptr::with_exposed_provenance::<Cpu>(at as usize);
            at = unsafe { (&raw const (*cpu).tail.counters.link).read_volatile() };
        }
        false
    }

    fn link(cpu: &mut Cpu) {
        let address = ptr::from_mut(cpu).expose_provenance() as u64;
        if linked(address) {
            return;
        }
        let mut head = CPU_LIST.load(Ordering::Acquire);
        loop {
            cpu.tail.counters.link = head;
            match CPU_LIST.compare_exchange_weak(head, address, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return,
                Err(seen) => head = seen,
            }
        }
    }

    unsafe extern "C" {
        fn kw_rs_jit_generic(x: u64, cpu: u64, raw: u64, pc: u64) -> u64;
    }

    #[link(wasm_import_module = "bekernel")]
    unsafe extern "C" {
        fn kw_host_jit_caps() -> u32;
        fn kw_host_jit_compile(module: *const u8, length: usize, slot: u32, flags: u32) -> i32;
        fn kw_host_jit_free(slot: u32);
    }

    fn generic_address() -> u64 {
        kw_rs_jit_generic as *const () as usize as u64
    }

    #[must_use]
    #[derive(Clone, Copy, Debug, Default)]
    pub struct WasmPlatform;

    impl Platform for WasmPlatform {
        fn caps(&mut self) -> u32 {
            unsafe { kw_host_jit_caps() }
        }

        fn compile(&mut self, cpu: &mut Cpu, length: usize, slot: u32, flags: u32) -> bool {
            let module = cpu.tail.jit.buf.as_ptr();
            unsafe { kw_host_jit_compile(module, length, slot, flags) >= 0 }
        }

        fn free(&mut self, slot: u32) {
            unsafe { kw_host_jit_free(slot) };
        }

        fn table_slot(&self, entry: usize) -> u32 {
            u32::try_from(pool_function(entry)).unwrap_or(0)
        }

        fn generics(&self, caps: u32) -> Generics {
            generics_for(caps, Isa(0), generic_address())
        }

        fn emit(&mut self, cpu: &mut Cpu, members: &[u32], limit: &mut usize) -> Emitted {
            emit_indices(cpu, members, limit, generic_address())
        }

        fn read_irq(&self, address: u64) -> u32 {
            LinearMemory.read_irq(address)
        }

        fn register(&mut self, cpu: &mut Cpu) {
            link(cpu);
            let list = ptr::from_ref(&CPU_LIST).cast::<u8>();
            unsafe { kw_host_jit_compile(list, NO_MODULE, NO_SLOT, COMPILE_REGISTER) };
        }
    }

    pub type RustJit = Jit<WasmPlatform>;
}
