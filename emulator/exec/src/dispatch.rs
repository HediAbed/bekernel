use kwemu_state::{Exit, INSTRUCTION_BYTES};

use crate::context::Context;
use crate::error::{ExecError, MemoryFault};
use crate::families;
use crate::memory::Memory;
use crate::route::{Group, route};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Completion {
    Next = 0,
    Jump = 1,
    Trap = 2,
    Fault = 3,
    Unported = 4,
}

pub trait Outcome {
    fn executed(result: Result<Exit, MemoryFault>) -> Self;

    fn unported(group: Group) -> Self;
}

impl Outcome for Result<Exit, ExecError> {
    fn executed(result: Result<Exit, MemoryFault>) -> Self {
        result.map_err(ExecError::Memory)
    }

    fn unported(group: Group) -> Self {
        Err(ExecError::Unported(group))
    }
}

impl Outcome for Completion {
    fn executed(result: Result<Exit, MemoryFault>) -> Self {
        match result {
            Ok(Exit::Next) => Self::Next,
            Ok(Exit::Jump) => Self::Jump,
            Ok(Exit::Trap) => Self::Trap,
            Err(_) => Self::Fault,
        }
    }

    fn unported(_group: Group) -> Self {
        Self::Unported
    }
}

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Result<Exit, ExecError> {
    exec_group(cx, route(word), word)
}

#[expect(clippy::inline_always)]
#[inline(always)]
pub fn exec_group<M: Memory, R: Outcome>(cx: &mut Context<'_, M>, group: Group, word: u32) -> R {
    if group == Group::Unallocated {
        return R::executed(Ok(cx.illegal(word)));
    }
    families::exec_group(group, cx, word)
}

#[expect(clippy::inline_always)]
#[inline(always)]
pub(crate) fn retire<M: Memory, R: Outcome>(cx: &mut Context<'_, M>, result: Result<Exit, MemoryFault>) -> R {
    if result == Ok(Exit::Next) {
        cx.regs.pc = cx.regs.pc.wrapping_add(INSTRUCTION_BYTES);
    }
    R::executed(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_codes_keep_their_numbers() {
        assert_eq!(Completion::Next as u32, 0);
        assert_eq!(Completion::Jump as u32, 1);
        assert_eq!(Completion::Trap as u32, 2);
        assert_eq!(Completion::Fault as u32, 3);
        assert_eq!(Completion::Unported as u32, 4);
    }

    #[test]
    fn a_fault_keeps_its_address_in_the_typed_outcome_and_drops_it_in_the_code() {
        let fault = MemoryFault { address: 0x40, access: kwemu_state::Access::Write };
        assert_eq!(<Result<Exit, ExecError>>::executed(Err(fault)), Err(ExecError::Memory(fault)));
        assert_eq!(Completion::executed(Err(fault)), Completion::Fault);
        assert_eq!(Completion::unported(Group::Fp), Completion::Unported);
    }
}
