use std::fmt;

use kwemu_mmu::{Cpu, Event};
use kwemu_state::Registers;

use crate::abi::Parts;
use crate::machine::guest_memory;
use crate::space::GUEST_OFFSET;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stop {
    pub kind: u32,
    pub event: Event,
    pub pc: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Difference {
    Kind(Stop, Stop),
    Event(Event, Event),
    Instructions(u64, u64),
    Register { name: String, interpreter: u128, compiled: u128 },
    Monitor { interpreter: (u64, u64), compiled: (u64, u64) },
    Memory { offset: usize, interpreter: u8, compiled: u8 },
    Trap(Vec<String>),
}

impl fmt::Display for Difference {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Kind(interpreter, compiled) => {
                write!(formatter, "stop: interpreter {interpreter:?}, compiled {compiled:?}")
            }
            Self::Event(interpreter, compiled) => {
                write!(formatter, "event: interpreter {interpreter:?}, compiled {compiled:?}")
            }
            Self::Instructions(interpreter, compiled) => {
                write!(formatter, "instruction count: interpreter {interpreter}, compiled {compiled}")
            }
            Self::Register { name, interpreter, compiled } => {
                write!(formatter, "{name}: interpreter {interpreter:#x}, compiled {compiled:#x}")
            }
            Self::Monitor { interpreter, compiled } => {
                write!(formatter, "exclusive monitor: interpreter {interpreter:x?}, compiled {compiled:x?}")
            }
            Self::Memory { offset, interpreter, compiled } => write!(
                formatter,
                "guest memory byte {:#x}: interpreter {interpreter:#04x}, compiled {compiled:#04x}",
                offset + GUEST_OFFSET
            ),
            Self::Trap(failures) => write!(formatter, "host failures: {}", failures.join("; ")),
        }
    }
}

fn scalar(name: &str, interpreter: u64, compiled: u64) -> Option<Difference> {
    (interpreter != compiled).then(|| Difference::Register {
        name: name.to_owned(),
        interpreter: u128::from(interpreter),
        compiled: u128::from(compiled),
    })
}

fn registers(interpreter: &Registers, compiled: &Registers) -> Option<Difference> {
    for (index, (left, right)) in interpreter.x.iter().zip(&compiled.x).enumerate() {
        if let Some(found) = scalar(&format!("x{index}"), *left, *right) {
            return Some(found);
        }
    }
    let named = [
        ("sp", interpreter.sp, compiled.sp),
        ("pc", interpreter.pc, compiled.pc),
        ("nzcv", u64::from(interpreter.nzcv), u64::from(compiled.nzcv)),
        ("fpcr", u64::from(interpreter.fpcr), u64::from(compiled.fpcr)),
        ("fpsr", u64::from(interpreter.fpsr), u64::from(compiled.fpsr)),
        ("tpidr_el0", interpreter.tpidr_el0, compiled.tpidr_el0),
    ];
    if let Some(found) = named.iter().find_map(|(name, left, right)| scalar(name, *left, *right)) {
        return Some(found);
    }
    interpreter.v.iter().zip(&compiled.v).enumerate().find_map(|(index, (left, right))| {
        (left != right).then(|| Difference::Register {
            name: format!("v{index}"),
            interpreter: u128::from(*left),
            compiled: u128::from(*right),
        })
    })
}

fn monitor(interpreter: &Cpu, compiled: &Cpu) -> Option<Difference> {
    let left = (interpreter.hart.reservation, interpreter.hart.reservation_value);
    let right = (compiled.hart.reservation, compiled.hart.reservation_value);
    (left != right).then_some(Difference::Monitor { interpreter: left, compiled: right })
}

fn memory(interpreter: &[u8], compiled: &[u8]) -> Option<Difference> {
    let (left, right) = (guest_memory(interpreter), guest_memory(compiled));
    if left == right {
        return None;
    }
    let offset = left.iter().zip(right).position(|(a, b)| a != b)?;
    Some(Difference::Memory { offset, interpreter: left[offset], compiled: right[offset] })
}

#[must_use]
pub fn compare(interpreter: &Parts<'_>, compiled: &Parts<'_>, kinds: (u32, u32)) -> Option<Difference> {
    if kinds.0 != kinds.1 {
        let stop = |parts: &Parts<'_>, kind| Stop { kind, event: parts.cpu.head.ev, pc: parts.regs.pc };
        return Some(Difference::Kind(stop(interpreter, kinds.0), stop(compiled, kinds.1)));
    }
    if interpreter.cpu.head.ev != compiled.cpu.head.ev {
        return Some(Difference::Event(interpreter.cpu.head.ev, compiled.cpu.head.ev));
    }
    if interpreter.cpu.head.icount != compiled.cpu.head.icount {
        return Some(Difference::Instructions(interpreter.cpu.head.icount, compiled.cpu.head.icount));
    }
    registers(interpreter.regs, compiled.regs)
        .or_else(|| monitor(interpreter.cpu, compiled.cpu))
        .or_else(|| memory(interpreter.ram, compiled.ram))
}
