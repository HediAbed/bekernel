use std::fmt;

use kwemu_decode::decode;

use crate::drive::{Mismatch, execute};
use crate::encode::system::NOP;
use crate::program::Program;
use crate::space::CODE_BASE;
use crate::worlds::{NativeWorld, WasmWorld};

const WORD_BYTES: u64 = 4;
const CAP_STEP_DIVISOR: u64 = 2;

fn fails(native: &mut NativeWorld, wasm: &mut WasmWorld, program: &Program) -> Option<Mismatch> {
    execute(native, wasm, program).err()
}

fn without_word(program: &Program, index: usize) -> Program {
    let mut smaller = program.clone();
    smaller.code[index] = NOP;
    smaller
}

fn shorter(program: &Program) -> Option<Program> {
    let cap = program.plan.instruction_cap / CAP_STEP_DIVISOR;
    (cap > 0).then(|| {
        let mut smaller = program.clone();
        smaller.plan.instruction_cap = cap;
        smaller
    })
}

#[derive(Clone, Debug)]
pub struct Failure {
    pub program: Program,
    pub mismatch: Mismatch,
}

pub fn reduce(wasm: &mut WasmWorld, program: &Program, first: Mismatch) -> Failure {
    let mut native = NativeWorld::new();
    let mut current = program.clone();
    let mut mismatch = first;
    while let Some(smaller) = shorter(&current) {
        match fails(&mut native, wasm, &smaller) {
            Some(found) => (current, mismatch) = (smaller, found),
            None => break,
        }
    }
    for index in 0..current.code.len() {
        if current.code[index] == NOP {
            continue;
        }
        let smaller = without_word(&current, index);
        if let Some(found) = fails(&mut native, wasm, &smaller) {
            (current, mismatch) = (smaller, found);
        }
    }
    Failure { program: current, mismatch }
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let program = &self.program;
        writeln!(formatter, "seed {}: {}", program.seed, self.mismatch)?;
        writeln!(formatter, "plan {:?}", program.plan)?;
        writeln!(formatter, "address space {:?}", program.space)?;
        writeln!(
            formatter,
            "data seed {:#x}, initial registers {:x?}",
            program.data_seed, program.registers
        )?;
        writeln!(formatter, "{} words, the ones below are not NOP", program.code.len())?;
        for (index, word) in program.code.iter().enumerate().filter(|(_, word)| **word != NOP) {
            let pc = CODE_BASE + index as u64 * WORD_BYTES;
            writeln!(formatter, "{pc:#x}: {word:#010x} {:?}", decode(*word, pc, false).op.kind)?;
        }
        Ok(())
    }
}
