use core::mem::{align_of, offset_of, size_of};

use kwemu_mmu::heat::word_of;
use kwemu_mmu::{Cpu, Event};
use kwemu_state::isa::Feature;
use kwemu_state::layout::values;
use kwemu_state::{Access, Registers, TrapKind};

use crate::header::{
    self, KW_ABI_VERSION, KW_ACCESS_EXEC, KW_ACCESS_READ, KW_ACCESS_WRITE, KW_CPU_SIZE, KW_EV_BREAKPOINT,
    KW_EV_BUDGET, KW_EV_FAULT, KW_EV_ILLEGAL, KW_EV_INTERRUPT, KW_EV_MISALIGNED, KW_EV_SYSCALL, KW_ISA_AES,
    KW_ISA_CRC32, KW_ISA_LSE, KW_ISA_PMULL, KW_ISA_SHA1, KW_ISA_SHA2, KW_ISA_SHA3, KW_ISA_SHA512, kw_cpu,
    kw_event, kw_regs,
};

const _: () = {
    assert!(KW_ABI_VERSION == values::ABI_VERSION as u64);
    assert!(KW_CPU_SIZE == values::CPU_SIZE_LIMIT as u64);
    assert!(word_of(values::ABI_VERSION) as u64 == KW_ABI_VERSION);
};

const _: () = {
    assert!(size_of::<Registers>() == kw_regs::SIZE);
    assert!(align_of::<Registers>() == kw_regs::ALIGN);
    assert!(offset_of!(Registers, x) == kw_regs::offset::X);
    assert!(offset_of!(Registers, sp) == kw_regs::offset::SP);
    assert!(offset_of!(Registers, pc) == kw_regs::offset::PC);
    assert!(offset_of!(Registers, nzcv) == kw_regs::offset::NZCV);
    assert!(offset_of!(Registers, fpcr) == kw_regs::offset::FPCR);
    assert!(offset_of!(Registers, fpsr) == kw_regs::offset::FPSR);
    assert!(offset_of!(Registers, reserved) == kw_regs::offset::PAD);
    assert!(offset_of!(Registers, tpidr_el0) == kw_regs::offset::TPIDR_EL0);
    assert!(offset_of!(Registers, v) == kw_regs::offset::V);
};

const _: () = {
    assert!(size_of::<Event>() == kw_event::SIZE);
    assert!(align_of::<Event>() == kw_event::ALIGN);
    assert!(offset_of!(Event, kind) == kw_event::offset::KIND);
    assert!(offset_of!(Event, access) == kw_event::offset::ACCESS);
    assert!(offset_of!(Event, addr) == kw_event::offset::ADDR);
    assert!(offset_of!(Event, insn) == kw_event::offset::INSN);
};

const _: () = {
    assert!(size_of::<usize>() == size_of::<u64>());
    assert!(offset_of!(Cpu, head.phys_base) == kw_cpu::offset::PHYS_BASE);
    assert!(offset_of!(Cpu, head.pgd) == kw_cpu::offset::PGD);
    assert!(offset_of!(Cpu, head.irq_pending) == kw_cpu::offset::IRQ_PENDING);
    assert!(offset_of!(Cpu, head.budget) == kw_cpu::offset::BUDGET);
    assert!(offset_of!(Cpu, head.icount) == kw_cpu::offset::ICOUNT);
    assert!(offset_of!(Cpu, head.ev) == kw_cpu::offset::EV);
    assert!(offset_of!(Cpu, head.jit_busy) == kw_cpu::offset::JIT_BUSY);
    assert!(offset_of!(Cpu, head.flush_all) == kw_cpu::offset::FLUSH_ALL);
    assert!(offset_of!(Cpu, hart) >= kw_cpu::SIZE);
    assert!(size_of::<Cpu>() as u64 <= KW_CPU_SIZE);
    assert!(align_of::<Cpu>() == align_of::<u64>());
    assert!(header::kw_cpu::ALIGN == align_of::<u64>());
};

const _: () = {
    assert!(TrapKind::Budget as u64 == KW_EV_BUDGET);
    assert!(TrapKind::Syscall as u64 == KW_EV_SYSCALL);
    assert!(TrapKind::Fault as u64 == KW_EV_FAULT);
    assert!(TrapKind::Illegal as u64 == KW_EV_ILLEGAL);
    assert!(TrapKind::Breakpoint as u64 == KW_EV_BREAKPOINT);
    assert!(TrapKind::Misaligned as u64 == KW_EV_MISALIGNED);
    assert!(TrapKind::Interrupt as u64 == KW_EV_INTERRUPT);
    assert!(Access::Read as u64 == KW_ACCESS_READ);
    assert!(Access::Write as u64 == KW_ACCESS_WRITE);
    assert!(Access::Exec as u64 == KW_ACCESS_EXEC);
};

const _: () = {
    assert!(Feature::Aes.bit() == KW_ISA_AES);
    assert!(Feature::Pmull.bit() == KW_ISA_PMULL);
    assert!(Feature::Sha1.bit() == KW_ISA_SHA1);
    assert!(Feature::Sha2.bit() == KW_ISA_SHA2);
    assert!(Feature::Crc32.bit() == KW_ISA_CRC32);
    assert!(Feature::Lse.bit() == KW_ISA_LSE);
    assert!(Feature::Sha512.bit() == KW_ISA_SHA512);
    assert!(Feature::Sha3.bit() == KW_ISA_SHA3);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_public_part_of_the_cpu_ends_with_its_last_field() {
        assert_eq!(kw_cpu::SIZE, kw_cpu::offset::FLUSH_ALL + size_of::<u32>());
    }

    #[test]
    fn the_register_block_is_the_documented_800_bytes_aligned_to_a_vector() {
        assert_eq!((kw_regs::SIZE, kw_regs::ALIGN), (800, 16));
    }
}
