#![allow(unsafe_code)]

use core::ptr;

use kwemu_interp::abi::code_epoch;
use kwemu_interp::{LinearGuest, run};
use kwemu_jit::abi::RustJit;
use kwemu_mmu::Cpu;
use kwemu_mmu::abi::LinearMemory;
use kwemu_mmu::heat::word_of;
use kwemu_state::Registers;
use kwemu_state::isa::IMPLEMENTED;
use kwemu_state::layout::values;

use crate::lifecycle;
use crate::reference::run_reference;

const ABI_VERSION: u32 = word_of(values::ABI_VERSION);
const CPU_BYTES: usize = values::CPU_SIZE_LIMIT;

#[unsafe(no_mangle)]
extern "C" fn kw_cpu_init(cpu: *mut Cpu) {
    unsafe {
        ptr::write_bytes(cpu.cast::<u8>(), 0, CPU_BYTES);
        lifecycle::init_cpu(&LinearMemory, code_epoch(), &mut RustJit::default(), &mut *cpu);
    }
}

#[unsafe(no_mangle)]
extern "C" fn kw_run(cpu: &mut Cpu, regs: &mut Registers) -> u32 {
    run(&mut LinearGuest, &mut RustJit::default(), cpu, regs)
}

#[unsafe(no_mangle)]
extern "C" fn kw_set_pgd(cpu: &mut Cpu, pgd: u64) {
    lifecycle::set_pgd(cpu, pgd);
}

#[unsafe(no_mangle)]
extern "C" fn kw_flush_tlb_all(cpu: &mut Cpu) {
    cpu.flush_all();
}

#[unsafe(no_mangle)]
extern "C" fn kw_flush_tlb_range(cpu: &mut Cpu, start: u64, end: u64) {
    cpu.flush_range(start, end);
}

#[unsafe(no_mangle)]
extern "C" fn kw_clear_reservation(cpu: &mut Cpu) {
    lifecycle::clear_reservation(cpu);
}

#[unsafe(no_mangle)]
extern "C" fn kw_abi_version() -> u32 {
    ABI_VERSION
}

#[unsafe(no_mangle)]
extern "C" fn kw_isa_supported() -> u64 {
    IMPLEMENTED
}

#[unsafe(no_mangle)]
extern "C" fn kw_set_isa(cpu: &mut Cpu, isa: u64) -> u64 {
    lifecycle::set_isa(&mut RustJit::default(), cpu, isa)
}

#[unsafe(no_mangle)]
extern "C" fn kw_host_reset(cpu: &mut Cpu) {
    lifecycle::host_reset(&LinearMemory, code_epoch(), &mut RustJit::default(), cpu);
}

#[unsafe(no_mangle)]
extern "C" fn kw_debug_run_ref(cpu: &mut Cpu, regs: &mut Registers) -> u32 {
    run_reference(&mut LinearGuest, cpu, regs)
}

#[unsafe(no_mangle)]
extern "C" fn kw_debug_last_stop(cpu: &Cpu, block: &mut u64) -> u32 {
    let stop = lifecycle::last_stop(cpu);
    *block = stop.block;
    stop.tier
}

#[cfg(test)]
mod tests {
    use kwemu_mmu::abi::boxed_cpu;

    use super::*;

    const CACHED_PC: u64 = 0x40_0100;
    const CACHED_INFO: u64 = 77;
    const OTHER_PAGE: u64 = 0x80_0000;
    const PAGE_BYTES: u64 = 4096;

    fn remembers(cpu: &Cpu) -> bool {
        cpu.tail.chain.find(CACHED_PC).is_some()
    }

    fn with_a_transfer() -> std::boxed::Box<Cpu> {
        let mut cpu = boxed_cpu();
        cpu.tail.chain.insert(CACHED_PC, CACHED_INFO);
        cpu
    }

    #[test]
    fn the_flush_entry_points_forget_the_transfers_of_the_pages_they_flush() {
        let mut cpu = with_a_transfer();
        kw_flush_tlb_all(&mut cpu);
        assert!(!remembers(&cpu));
        cpu.tail.chain.insert(CACHED_PC, CACHED_INFO);
        kw_flush_tlb_range(&mut cpu, OTHER_PAGE, OTHER_PAGE + PAGE_BYTES);
        assert!(remembers(&cpu));
        kw_flush_tlb_range(&mut cpu, CACHED_PC, CACHED_PC + 1);
        assert!(!remembers(&cpu));
    }
}
