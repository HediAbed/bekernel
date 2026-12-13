use crate::encode::branch::supervisor_call;
use crate::encode::integer::move_wide;
use crate::encode::memory::load_store_unsigned;
use crate::encode::system::{
    DATA_MEMORY_BARRIER, DATA_SYNC_BARRIER, INSTRUCTION_BARRIER, NOP, SystemRegister, read_system,
    write_system,
};
use crate::generate::integer::Generator;
use crate::generate::registers::{IRQ_POINTER, scratch, source};
use crate::rng::{Rng, Span};

const CLEAR_EXCLUSIVE: u32 = 0xd503_305f;
const SYSTEM_REGISTERS: [SystemRegister; 4] =
    [SystemRegister::Nzcv, SystemRegister::Fpcr, SystemRegister::Fpsr, SystemRegister::ThreadPointer];
const BARRIERS: [u32; 4] = [DATA_MEMORY_BARRIER, DATA_SYNC_BARRIER, INSTRUCTION_BARRIER, NOP];
const SYSCALL_NUMBERS: Span = Span::new(0, 255);
const RAISE_REGISTER: u32 = 15;
const WORD_SIZE: u32 = 2;
const MOVE_ZERO: u32 = 2;
const STORE_OPCODE: u32 = 0;

pub const FAMILIES: [(Generator, u32); 5] =
    [(barrier, 3), (move_system, 4), (clear_exclusive, 1), (syscall, 1), (raise_interrupt, 1)];

fn barrier(rng: &mut Rng) -> Vec<u32> {
    vec![rng.pick(&BARRIERS)]
}

fn move_system(rng: &mut Rng) -> Vec<u32> {
    let register = rng.pick(&SYSTEM_REGISTERS);
    if rng.flip() {
        vec![read_system(register, scratch(rng))]
    } else {
        vec![write_system(register, source(rng))]
    }
}

fn clear_exclusive(_rng: &mut Rng) -> Vec<u32> {
    vec![CLEAR_EXCLUSIVE]
}

fn syscall(rng: &mut Rng) -> Vec<u32> {
    vec![supervisor_call(rng.within(SYSCALL_NUMBERS))]
}

fn raise_interrupt(_rng: &mut Rng) -> Vec<u32> {
    vec![
        move_wide(false, MOVE_ZERO, 0, 1, RAISE_REGISTER),
        load_store_unsigned(WORD_SIZE, false, STORE_OPCODE, 0, (IRQ_POINTER, RAISE_REGISTER)),
    ]
}
