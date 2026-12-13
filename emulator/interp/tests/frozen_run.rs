mod support;

use kwemu_frozen::{Digest, assert_frozen};
use kwemu_interp::run;
use kwemu_mmu::{Cpu, NoJit};
use kwemu_state::Registers;
use support::*;

const PROGRAMS: u64 = 30_000;
const PROGRAMS_PER_CPU: u64 = 50;
const SEED: u64 = 0x9e37_79b9_7f4a_7c15;
const BUDGET: u64 = 4_000;
const CODE: u64 = BASE + 2 * PAGE;
const DATA_REGISTER: u32 = 20;
const COUNTER_REGISTER: u32 = 19;
const WORKING_REGISTERS: u64 = 10;
const SEGMENTS: u64 = 12;
const BODY_WORDS: u64 = 5;
const MAX_ITERATIONS: u64 = 6;
const DATA_WORDS: u64 = 200;
const SVC: u32 = 0xd400_0001;
const MOVZ_X: u32 = 0xd280_0000;
const ADD_IMMEDIATE: u32 = 0x9100_0000;
const SUB_IMMEDIATE: u32 = 0xd100_0000;
const SUBS_IMMEDIATE: u32 = 0xf100_0000;
const LOGICAL: [u32; 3] = [0x8a00_0000, 0xaa00_0000, 0xca00_0000];
const LDR_X: u32 = 0xf940_0000;
const STR_X: u32 = 0xf900_0000;
const LDRB: u32 = 0x3940_0000;
const STRB: u32 = 0x3900_0000;
const CBNZ: u32 = 0xb500_0000;
const CBZ: u32 = 0xb400_0000;
const BRANCH: u32 = 0x1400_0000;
const BRANCH_CONDITION: u32 = 0x5400_0000;
const IMMEDIATE_SHIFT: u32 = 10;
const SECOND_REGISTER_SHIFT: u32 = 16;
const FIRST_REGISTER_SHIFT: u32 = 5;
const OFFSET_19_SHIFT: u32 = 5;
const OFFSET_19_MASK: u32 = 0x7_ffff;
const OFFSET_26_MASK: u32 = 0x03ff_ffff;
const IMMEDIATE_12: u64 = 4096;
const CONDITIONS: u64 = 16;
const FROZEN_RUNS: u64 = 0x2a9b_32cd_82d6_c559;

fn word(base: u32, immediate: u64, first: u64, destination: u64) -> u32 {
    base | u32::try_from(immediate).unwrap_or_default() << IMMEDIATE_SHIFT
        | u32::try_from(first).unwrap_or_default() << FIRST_REGISTER_SHIFT
        | u32::try_from(destination).unwrap_or_default()
}

fn working(random: &mut Random) -> u64 {
    random.below(WORKING_REGISTERS)
}

fn memory_word(base: u32, random: &mut Random, scale: u64) -> u32 {
    let offset = random.below(IMMEDIATE_12 / scale / 2);
    word(base, offset, u64::from(DATA_REGISTER), working(random))
}

fn straight_word(random: &mut Random) -> u32 {
    match random.below(10) {
        0 => word(ADD_IMMEDIATE, random.below(IMMEDIATE_12), working(random), working(random)),
        1 => word(SUB_IMMEDIATE, random.below(IMMEDIATE_12), working(random), working(random)),
        2 => word(SUBS_IMMEDIATE, random.below(IMMEDIATE_12), working(random), working(random)),
        3 => {
            MOVZ_X
                | u32::try_from(random.below(1 << 16)).unwrap_or_default() << FIRST_REGISTER_SHIFT
                | u32::try_from(working(random)).unwrap_or_default()
        }
        4 | 5 => {
            LOGICAL[random.index(LOGICAL.len())]
                | u32::try_from(working(random)).unwrap_or_default() << SECOND_REGISTER_SHIFT
                | u32::try_from(working(random)).unwrap_or_default() << FIRST_REGISTER_SHIFT
                | u32::try_from(working(random)).unwrap_or_default()
        }
        6 => memory_word(LDR_X, random, 8),
        7 => memory_word(STR_X, random, 8),
        8 => memory_word(LDRB, random, 1),
        _ => memory_word(STRB, random, 1),
    }
}

fn forward_branch(random: &mut Random, remaining: u64) -> u32 {
    let distance = u32::try_from(1 + random.below(remaining.max(1))).unwrap_or(1);
    match random.below(4) {
        0 => BRANCH | (distance & OFFSET_26_MASK),
        1 => {
            CBNZ | (distance & OFFSET_19_MASK) << OFFSET_19_SHIFT
                | u32::try_from(working(random)).unwrap_or_default()
        }
        2 => {
            CBZ | (distance & OFFSET_19_MASK) << OFFSET_19_SHIFT
                | u32::try_from(working(random)).unwrap_or_default()
        }
        _ => {
            BRANCH_CONDITION
                | (distance & OFFSET_19_MASK) << OFFSET_19_SHIFT
                | u32::try_from(random.below(CONDITIONS)).unwrap_or_default()
        }
    }
}

fn loop_segment(random: &mut Random, program: &mut Vec<u32>) {
    let iterations = 1 + random.below(MAX_ITERATIONS);
    program.push(
        MOVZ_X | u32::try_from(iterations).unwrap_or_default() << FIRST_REGISTER_SHIFT | COUNTER_REGISTER,
    );
    let head = program.len();
    program.push(word(SUBS_IMMEDIATE, 1, u64::from(COUNTER_REGISTER), u64::from(COUNTER_REGISTER)));
    for _ in 0..=random.below(BODY_WORDS) {
        program.push(straight_word(random));
    }
    let back = u32::try_from(program.len() - head).unwrap_or_default();
    program.push(CBNZ | (0_u32.wrapping_sub(back) & OFFSET_19_MASK) << OFFSET_19_SHIFT | COUNTER_REGISTER);
}

fn program(random: &mut Random) -> Vec<u32> {
    let mut words = Vec::new();
    for _ in 0..=random.below(SEGMENTS) {
        match random.below(4) {
            0 => loop_segment(random, &mut words),
            1 => words.push(forward_branch(random, 3)),
            _ => {
                for _ in 0..=random.below(BODY_WORDS) {
                    words.push(straight_word(random));
                }
            }
        }
    }
    words.extend([SVC; 4]);
    words
}

fn start_registers(random: &mut Random) -> Registers {
    let mut regs = registers(random);
    for register in 0..WORKING_REGISTERS {
        regs.x[usize::try_from(register).unwrap_or_default()] = random.below(DATA_WORDS);
    }
    regs.x[DATA_REGISTER as usize] = BASE;
    regs.pc = CODE;
    regs
}

fn push_run(digest: &mut Digest, cpu: &Cpu, regs: &Registers, guest: &TestGuest, stop: u32) {
    digest.push(u64::from(stop));
    digest.push(cpu.head.icount);
    digest.push(cpu.head.budget);
    let event = cpu.head.ev;
    for word in [u64::from(event.kind), u64::from(event.access), event.addr, event.insn] {
        digest.push(word);
    }
    for slot in regs.slots_ref() {
        digest.push(*slot);
    }
    for counter in [guest.slow_loads, guest.slow_stores, guest.slow_lookups, guest.executed, guest.retires] {
        digest.push(counter);
    }
    digest.push(u64::from(cpu.tail.a64.stop_tier));
    digest.push(cpu.tail.a64.stop_block);
    digest.push_bytes(&memory_bytes(guest));
}

#[test]
fn generated_programs_still_run_to_the_same_state_through_the_run_loop() {
    let mut random = Random(SEED);
    let mut digest = Digest::new();
    let mut cpu = run_cpu();
    for number in 0..PROGRAMS {
        if number % PROGRAMS_PER_CPU == 0 {
            cpu = run_cpu();
        }
        let words = program(&mut random);
        let mut guest = TestGuest::new();
        fill_memory(&mut guest, &mut random);
        guest.load_code(CODE, &words);
        let mut regs = start_registers(&mut random);
        cpu.head.budget = BUDGET;
        let stop = run(&mut guest, &mut NoJit, &mut cpu, &mut regs);
        push_run(&mut digest, &cpu, &regs, &guest, stop);
    }
    assert_frozen("run loop", digest.finish(), FROZEN_RUNS);
}
