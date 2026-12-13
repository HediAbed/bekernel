use kwemu_exec::Completion;
use kwemu_exec::families::branch::finish_counter;
use kwemu_interp::coherence::interrupt_pending;
use kwemu_interp::events::{StopTier, event, fault_event, stop_event, trap_event};
use kwemu_interp::guest::Guest;
use kwemu_mmu::Cpu;
use kwemu_state::{INSTRUCTION_BYTES, Registers, TrapKind};

const POLL_EVERY: u32 = 64;

struct Budget {
    start: u64,
    left: u64,
}

impl Budget {
    const fn charge(&mut self) {
        self.left = self.left.wrapping_sub(1);
    }

    const fn retired(&self) -> u64 {
        self.start.wrapping_sub(self.left)
    }
}

pub fn run_reference<G: Guest>(guest: &mut G, cpu: &mut Cpu, regs: &mut Registers) -> u32 {
    let mut budget = Budget { start: cpu.head.budget, left: cpu.head.budget };
    let kind = step_until_event(guest, cpu, regs, &mut budget);
    cpu.head.budget = budget.left;
    cpu.head.icount = cpu.head.icount.wrapping_add(budget.retired());
    kind
}

fn step_until_event<G: Guest>(
    guest: &mut G,
    cpu: &mut Cpu,
    regs: &mut Registers,
    budget: &mut Budget,
) -> u32 {
    let irq = cpu.head.irq_pending;
    if interrupt_pending(guest, irq) {
        return stop_event(cpu, TrapKind::Interrupt, StopTier::Entry, 0);
    }
    let mut since_poll = 0;
    loop {
        if budget.left == 0 {
            return stop_event(cpu, TrapKind::Budget, StopTier::Budget, 0);
        }
        if !regs.pc.is_multiple_of(INSTRUCTION_BYTES) {
            return event(cpu, TrapKind::Misaligned, 0, regs.pc, 0);
        }
        let completion = match guest.fetch(cpu, regs.pc) {
            Some(word) => guest.exec(cpu, regs, word),
            None => Completion::Fault,
        };
        cpu.front.smc = 0;
        match completion {
            Completion::Fault => return fault_event(cpu),
            Completion::Next => {
                budget.charge();
                since_poll += 1;
                if since_poll < POLL_EVERY {
                    continue;
                }
            }
            Completion::Jump => budget.charge(),
            Completion::Trap if cpu.hart.trap == TrapKind::Counter as u32 => {
                finish_counter(regs, &cpu.hart, cpu.head.icount.wrapping_add(budget.retired()));
                budget.charge();
                since_poll += 1;
                if since_poll < POLL_EVERY {
                    continue;
                }
            }
            Completion::Trap => {
                if cpu.hart.trap == TrapKind::Syscall as u32 {
                    budget.charge();
                }
                return trap_event(cpu, regs);
            }
            Completion::Unported => unreachable!(),
        }
        since_poll = 0;
        if interrupt_pending(guest, irq) {
            return stop_event(cpu, TrapKind::Interrupt, StopTier::Reference, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::boxed::Box;
    use std::collections::VecDeque;
    use std::vec::Vec;

    use kwemu_interp::coherence::EpochCell;
    use kwemu_interp::guest::StoreValues;
    use kwemu_mmu::abi::boxed_cpu;
    use kwemu_mmu::{Event, Host, LookupError, Rmw, Scalar};

    use super::*;

    const START: u64 = 0x1000;
    const ICOUNT: u64 = 100;
    const TRAP_WORD: u64 = 0xd400_0001;
    const COUNTER_REGISTER: u64 = 3;
    const IRQ_ADDRESS: u64 = 0x77;

    #[derive(Debug, Clone, Copy)]
    enum Step {
        Next,
        InterruptThenNext,
        InterruptThenJump,
        Trap(TrapKind, u64),
        Fault,
    }

    #[derive(Debug)]
    struct Scripted {
        steps: VecDeque<Step>,
        executed: Vec<u64>,
        unfetchable: Option<u64>,
        interrupt: u32,
        epoch: EpochCell,
    }

    impl Scripted {
        fn new(steps: &[Step]) -> Self {
            Self {
                steps: steps.iter().copied().collect(),
                executed: Vec::new(),
                unfetchable: None,
                interrupt: 0,
                epoch: EpochCell::new(),
            }
        }
    }

    impl Host for Scripted {
        fn read<T: Scalar>(&self, _addr: u64) -> T {
            T::narrow(0)
        }

        fn write<T: Scalar>(&mut self, _addr: u64, _value: T) {}

        fn read_irq(&self, _addr: u64) -> u32 {
            self.interrupt
        }

        fn read_epoch(&self, _addr: u64) -> u64 {
            0
        }

        fn atomic_rmw<T: Scalar>(&mut self, _addr: u64, _operation: Rmw, operand: T) -> T {
            operand
        }
    }

    impl Guest for Scripted {
        fn epoch_cell(&self) -> &EpochCell {
            &self.epoch
        }

        fn load_slow(&mut self, _cpu: &mut Cpu, _va: u64, _bytes: u64) -> u64 {
            0
        }

        fn store_slow(&mut self, _cpu: &mut Cpu, _va: u64, _bytes: u64, _value: u64) -> u32 {
            0
        }

        fn store_n_slow(
            &mut self,
            _cpu: &mut Cpu,
            _va: u64,
            _stride: u64,
            _values: StoreValues,
            _count: u64,
        ) -> u32 {
            0
        }

        fn retire_all(&mut self, _cpu: &mut Cpu) {}

        fn exec(&mut self, cpu: &mut Cpu, regs: &mut Registers, _word: u32) -> Completion {
            self.executed.push(regs.pc);
            let step = self.steps.pop_front().unwrap_or(Step::Next);
            match step {
                Step::Next => {
                    regs.pc += INSTRUCTION_BYTES;
                    Completion::Next
                }
                Step::InterruptThenNext => {
                    self.interrupt = 1;
                    regs.pc += INSTRUCTION_BYTES;
                    Completion::Next
                }
                Step::InterruptThenJump => {
                    self.interrupt = 1;
                    regs.pc += INSTRUCTION_BYTES;
                    Completion::Jump
                }
                Step::Trap(kind, value) => {
                    cpu.hart.raise(kind, value);
                    Completion::Trap
                }
                Step::Fault => {
                    cpu.front.fault_access = 1;
                    cpu.front.fault_addr = regs.pc;
                    Completion::Fault
                }
            }
        }

        fn lookup_slow(&mut self, _cpu: &mut Cpu, _pc: u64) -> Result<usize, LookupError> {
            Err(LookupError::PageFault)
        }

        fn fetch(&mut self, _cpu: &mut Cpu, va: u64) -> Option<u32> {
            (self.unfetchable != Some(va)).then_some(0)
        }
    }

    fn run(guest: &mut Scripted, budget: u64) -> (u32, Box<Cpu>, Registers) {
        let mut cpu = boxed_cpu();
        let mut regs = Registers::ZERO;
        regs.pc = START;
        cpu.head.budget = budget;
        cpu.head.icount = ICOUNT;
        let kind = run_reference(guest, &mut cpu, &mut regs);
        (kind, cpu, regs)
    }

    #[test]
    fn it_stops_with_a_budget_event_when_the_budget_is_spent_and_charges_every_instruction() {
        let mut guest = Scripted::new(&[]);
        let (kind, cpu, regs) = run(&mut guest, 5);
        assert_eq!(kind, TrapKind::Budget as u32);
        assert_eq!((cpu.head.budget, cpu.head.icount), (0, ICOUNT + 5));
        assert_eq!(regs.pc, START + 5 * INSTRUCTION_BYTES);
        assert_eq!(cpu.tail.a64.stop_tier, StopTier::Budget as u32);
    }

    #[test]
    fn it_stops_at_once_when_the_budget_is_zero() {
        let mut guest = Scripted::new(&[]);
        let (kind, cpu, _) = run(&mut guest, 0);
        assert_eq!(kind, TrapKind::Budget as u32);
        assert_eq!(guest.executed, Vec::<u64>::new());
        assert_eq!(cpu.head.icount, ICOUNT);
    }

    #[test]
    fn a_pc_that_is_not_word_aligned_is_a_misaligned_event_before_anything_runs() {
        let mut guest = Scripted::new(&[]);
        let mut cpu = boxed_cpu();
        let mut regs = Registers::ZERO;
        regs.pc = START + 2;
        cpu.head.budget = 4;
        assert_eq!(run_reference(&mut guest, &mut cpu, &mut regs), TrapKind::Misaligned as u32);
        assert_eq!(
            cpu.head.ev,
            Event { kind: TrapKind::Misaligned as u32, access: 0, addr: START + 2, insn: 0 }
        );
        assert_eq!(guest.executed, Vec::<u64>::new());
    }

    #[test]
    fn a_fault_reports_the_access_and_address_and_does_not_charge_the_instruction() {
        let mut guest = Scripted::new(&[Step::Next, Step::Fault]);
        let (kind, cpu, _) = run(&mut guest, 9);
        assert_eq!(kind, TrapKind::Fault as u32);
        assert_eq!(cpu.head.ev, Event { kind: 2, access: 1, addr: START + INSTRUCTION_BYTES, insn: 0 });
        assert_eq!((cpu.head.budget, cpu.head.icount), (8, ICOUNT + 1));
    }

    #[test]
    fn a_fetch_that_fails_is_a_fault() {
        let mut guest = Scripted::new(&[]);
        guest.unfetchable = Some(START);
        let (kind, cpu, _) = run(&mut guest, 3);
        assert_eq!(kind, TrapKind::Fault as u32);
        assert_eq!(cpu.head.budget, 3);
    }

    #[test]
    fn a_syscall_retires_and_moves_the_pc_past_it() {
        let mut guest = Scripted::new(&[Step::Trap(TrapKind::Syscall, 0)]);
        let (kind, cpu, regs) = run(&mut guest, 4);
        assert_eq!(kind, TrapKind::Syscall as u32);
        assert_eq!(regs.pc, START + INSTRUCTION_BYTES);
        assert_eq!((cpu.head.budget, cpu.head.icount), (3, ICOUNT + 1));
    }

    #[test]
    fn an_illegal_instruction_does_not_retire() {
        let mut guest = Scripted::new(&[Step::Trap(TrapKind::Illegal, TRAP_WORD)]);
        let (kind, cpu, regs) = run(&mut guest, 4);
        assert_eq!(kind, TrapKind::Illegal as u32);
        assert_eq!(regs.pc, START);
        assert_eq!(cpu.head.ev.insn, TRAP_WORD);
        assert_eq!(cpu.head.budget, 4);
    }

    #[test]
    fn reading_the_counter_gives_the_instructions_retired_before_it_and_the_run_goes_on() {
        let mut guest = Scripted::new(&[Step::Next, Step::Trap(TrapKind::Counter, COUNTER_REGISTER)]);
        let (kind, cpu, regs) = run(&mut guest, 3);
        assert_eq!(kind, TrapKind::Budget as u32);
        assert_eq!(regs.x[usize::try_from(COUNTER_REGISTER).unwrap()], ICOUNT + 1);
        assert_eq!(cpu.head.icount, ICOUNT + 3);
    }

    fn run_with_irq(guest: &mut Scripted, budget: u64) -> (u32, Box<Cpu>) {
        let mut cpu = boxed_cpu();
        let mut regs = Registers::ZERO;
        cpu.head.budget = budget;
        cpu.head.icount = ICOUNT;
        cpu.head.irq_pending = IRQ_ADDRESS;
        let kind = run_reference(guest, &mut cpu, &mut regs);
        (kind, cpu)
    }

    #[test]
    fn an_interrupt_already_pending_stops_the_run_before_the_first_instruction() {
        let mut guest = Scripted::new(&[]);
        guest.interrupt = 1;
        let (kind, cpu) = run_with_irq(&mut guest, 9);
        assert_eq!(kind, TrapKind::Interrupt as u32);
        assert_eq!(cpu.tail.a64.stop_tier, StopTier::Entry as u32);
        assert_eq!(guest.executed, Vec::<u64>::new());
        assert_eq!(cpu.head.icount, ICOUNT);
    }

    #[test]
    fn an_interrupt_is_seen_right_after_a_taken_branch() {
        let mut guest = Scripted::new(&[Step::Next, Step::InterruptThenJump]);
        let (kind, cpu) = run_with_irq(&mut guest, 100);
        assert_eq!(kind, TrapKind::Interrupt as u32);
        assert_eq!(cpu.tail.a64.stop_tier, StopTier::Reference as u32);
        assert_eq!(cpu.head.icount, ICOUNT + 2);
    }

    #[test]
    fn straight_line_code_polls_for_an_interrupt_every_sixty_four_instructions() {
        let mut guest = Scripted::new(&[Step::InterruptThenNext]);
        let (kind, cpu) = run_with_irq(&mut guest, 1000);
        assert_eq!(kind, TrapKind::Interrupt as u32);
        assert_eq!(cpu.head.icount, ICOUNT + u64::from(POLL_EVERY));
    }
}
