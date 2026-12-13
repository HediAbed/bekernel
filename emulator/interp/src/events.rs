use kwemu_mmu::{Cpu, Event};
use kwemu_state::layout::values;
use kwemu_state::{INSTRUCTION_BYTES, Registers, TrapKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum StopTier {
    None = 0,
    Entry = 1,
    Reference = 2,
    Decoded = 3,
    Compiled = 4,
    Budget = 5,
}

const _: () = {
    assert!(StopTier::None as usize == values::STOP_NONE);
    assert!(StopTier::Entry as usize == values::STOP_ENTRY);
    assert!(StopTier::Reference as usize == values::STOP_REFERENCE);
    assert!(StopTier::Decoded as usize == values::STOP_DECODED);
    assert!(StopTier::Compiled as usize == values::STOP_COMPILED);
    assert!(StopTier::Budget as usize == values::STOP_BUDGET);
};

pub fn event(cpu: &mut Cpu, kind: TrapKind, access: u32, addr: u64, insn: u64) -> u32 {
    cpu.head.ev = Event { kind: kind as u32, access, addr, insn };
    kind as u32
}

pub fn stop_event(cpu: &mut Cpu, kind: TrapKind, tier: StopTier, block_pc: u64) -> u32 {
    cpu.tail.a64.stop_tier = tier as u32;
    cpu.tail.a64.stop_block = block_pc;
    event(cpu, kind, 0, 0, 0)
}

pub fn fault_event(cpu: &mut Cpu) -> u32 {
    let (access, addr) = (cpu.front.fault_access, cpu.front.fault_addr);
    event(cpu, TrapKind::Fault, access, addr, 0)
}

pub fn misaligned_event(cpu: &mut Cpu, pc: u64) -> u32 {
    event(cpu, TrapKind::Misaligned, 0, pc, 0)
}

pub fn trap_event(cpu: &mut Cpu, regs: &mut Registers) -> u32 {
    cpu.front.smc = 0;
    let value = cpu.hart.trap_value;
    match cpu.hart.trap_kind() {
        Some(TrapKind::Syscall) => {
            regs.pc = regs.pc.wrapping_add(INSTRUCTION_BYTES);
            event(cpu, TrapKind::Syscall, 0, 0, 0)
        }
        Some(TrapKind::Breakpoint) => event(cpu, TrapKind::Breakpoint, 0, regs.pc, value),
        Some(TrapKind::Misaligned) => event(cpu, TrapKind::Misaligned, 0, value, 0),
        _ => event(cpu, TrapKind::Illegal, 0, regs.pc, value),
    }
}

#[cfg(test)]
mod tests {
    use kwemu_mmu::abi::boxed_cpu;

    use super::*;

    const PC: u64 = 0x1000;
    const VALUE: u64 = 0xabc;
    const FAULT_ADDRESS: u64 = 0x7000_0123;

    #[test]
    fn a_syscall_moves_pc_past_the_svc_and_reports_nothing_else() {
        let mut cpu = boxed_cpu();
        let mut regs = Registers::ZERO;
        regs.pc = PC;
        cpu.hart.raise(TrapKind::Syscall, VALUE);
        cpu.front.smc = 1;
        assert_eq!(trap_event(&mut cpu, &mut regs), TrapKind::Syscall as u32);
        assert_eq!(regs.pc, PC + INSTRUCTION_BYTES);
        assert_eq!(cpu.head.ev, Event { kind: TrapKind::Syscall as u32, access: 0, addr: 0, insn: 0 });
        assert_eq!(cpu.front.smc, 0);
    }

    #[test]
    fn a_breakpoint_reports_pc_and_the_immediate_a_misaligned_trap_reports_the_value() {
        let mut cpu = boxed_cpu();
        let mut regs = Registers::ZERO;
        regs.pc = PC;
        cpu.hart.raise(TrapKind::Breakpoint, VALUE);
        trap_event(&mut cpu, &mut regs);
        assert_eq!(
            cpu.head.ev,
            Event { kind: TrapKind::Breakpoint as u32, access: 0, addr: PC, insn: VALUE }
        );
        cpu.hart.raise(TrapKind::Misaligned, VALUE);
        trap_event(&mut cpu, &mut regs);
        assert_eq!(cpu.head.ev, Event { kind: TrapKind::Misaligned as u32, access: 0, addr: VALUE, insn: 0 });
        assert_eq!(regs.pc, PC);
    }

    #[test]
    fn any_other_trap_is_illegal_at_pc() {
        let mut cpu = boxed_cpu();
        let mut regs = Registers::ZERO;
        regs.pc = PC;
        cpu.hart.raise(TrapKind::Fault, VALUE);
        assert_eq!(trap_event(&mut cpu, &mut regs), TrapKind::Illegal as u32);
        assert_eq!(cpu.head.ev, Event { kind: TrapKind::Illegal as u32, access: 0, addr: PC, insn: VALUE });
    }

    #[test]
    fn a_stop_records_its_tier_and_block_and_a_fault_the_access_and_address() {
        let mut cpu = boxed_cpu();
        assert_eq!(
            stop_event(&mut cpu, TrapKind::Interrupt, StopTier::Compiled, PC),
            TrapKind::Interrupt as u32
        );
        assert_eq!((cpu.tail.a64.stop_tier, cpu.tail.a64.stop_block), (StopTier::Compiled as u32, PC));
        cpu.front.fault_access = 1;
        cpu.front.fault_addr = FAULT_ADDRESS;
        fault_event(&mut cpu);
        assert_eq!(
            cpu.head.ev,
            Event { kind: TrapKind::Fault as u32, access: 1, addr: FAULT_ADDRESS, insn: 0 }
        );
        misaligned_event(&mut cpu, PC);
        assert_eq!(cpu.head.ev, Event { kind: TrapKind::Misaligned as u32, access: 0, addr: PC, insn: 0 });
    }
}
