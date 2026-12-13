#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Access {
    Read = 0,
    Write = 1,
    Exec = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum TrapKind {
    Budget = 0,
    Syscall = 1,
    Fault = 2,
    Illegal = 3,
    Breakpoint = 4,
    Misaligned = 5,
    Interrupt = 6,
    Counter = 0x100,
}

const _: () = {
    use crate::layout::values;

    assert!(TrapKind::Budget as usize == values::EV_BUDGET);
    assert!(TrapKind::Syscall as usize == values::EV_SYSCALL);
    assert!(TrapKind::Fault as usize == values::EV_FAULT);
    assert!(TrapKind::Illegal as usize == values::EV_ILLEGAL);
    assert!(TrapKind::Breakpoint as usize == values::EV_BREAKPOINT);
    assert!(TrapKind::Misaligned as usize == values::EV_MISALIGNED);
    assert!(TrapKind::Interrupt as usize == values::EV_INTERRUPT);
    assert!(TrapKind::Counter as usize == values::EV_COUNTER);
};

impl TrapKind {
    #[must_use]
    pub const fn from_raw(raw: u32) -> Option<Self> {
        const BUDGET: u32 = TrapKind::Budget as u32;
        const SYSCALL: u32 = TrapKind::Syscall as u32;
        const FAULT: u32 = TrapKind::Fault as u32;
        const ILLEGAL: u32 = TrapKind::Illegal as u32;
        const BREAKPOINT: u32 = TrapKind::Breakpoint as u32;
        const MISALIGNED: u32 = TrapKind::Misaligned as u32;
        const INTERRUPT: u32 = TrapKind::Interrupt as u32;
        const COUNTER: u32 = TrapKind::Counter as u32;
        match raw {
            BUDGET => Some(Self::Budget),
            SYSCALL => Some(Self::Syscall),
            FAULT => Some(Self::Fault),
            ILLEGAL => Some(Self::Illegal),
            BREAKPOINT => Some(Self::Breakpoint),
            MISALIGNED => Some(Self::Misaligned),
            INTERRUPT => Some(Self::Interrupt),
            COUNTER => Some(Self::Counter),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Next,
    Jump,
    Trap,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_every_discriminant_back() {
        for raw in [0, 1, 2, 3, 4, 5, 6, 0x100] {
            assert_eq!(TrapKind::from_raw(raw).map(|kind| kind as u32), Some(raw));
        }
        assert_eq!(TrapKind::from_raw(7), None);
    }
}
