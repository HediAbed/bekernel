#![allow(clippy::unwrap_used)]

mod support;

use kwemu_decode::{Kind, Op};
use kwemu_exec::{Context, ExecError, exec};
use kwemu_interp::Next;

use kwemu_mmu::Cpu;
use kwemu_state::{A64Private, Exit, Hart, Registers};
use support::*;

const CASES: u64 = 1_500_000;
const SEED: u64 = 0x9e37_79b9_7f4a_7c15;

struct Reference {
    regs: Registers,
    result: Result<Exit, ExecError>,
    guest: TestGuest,
}

fn reference(word: u32, regs: &Registers, guest: &TestGuest) -> Reference {
    let mut regs = *regs;
    let mut guest = guest.clone();
    let mut hart = Hart::new();
    let mut private = A64Private::ZERO;
    private.isa = kwemu_state::isa::IMPLEMENTED;
    let result = {
        let mut context =
            Context { regs: &mut regs, hart: &mut hart, private: &mut private, memory: &mut guest.memory };
        exec(&mut context, word)
    };
    Reference { regs, result, guest }
}

fn compare(cpu: &mut Cpu, word: u32, op: &Op, regs: &Registers, guest: &TestGuest, hits: &mut [u64; 90]) {
    let expected = reference(word, regs, guest);
    let side = side_form(op.kind);
    let forms = [Some(op.kind), side];
    for kind in forms.into_iter().flatten() {
        let op = Op { kind, ..*op };
        let (next, got, after) = tier(cpu, &op, regs, guest);
        hits[kind as usize] += 1;
        let tag = format!("word {word:08x} kind {kind:?} op {op:?}");
        let mut want = expected.regs;
        let mut have = got;
        match (&expected.result, next) {
            (Ok(Exit::Next), Next::Cont) => {
                want.pc = 0;
                have.pc = 0;
            }
            (Ok(Exit::Next), Next::Done) => {
                assert_eq!(have.pc, PC + 4, "{tag}");
                want.pc = 0;
                have.pc = 0;
            }
            (Ok(Exit::Jump), Next::Done | Next::Side) => {
                assert_eq!(have.pc, want.pc, "{tag}");
                want.pc = 0;
                have.pc = 0;
            }
            (Err(_), Next::Fault) => {
                want = Registers { pc: 0, ..*regs };
            }
            (result, next) => unreachable!("{tag}: reference {result:?}, tier {next:?}"),
        }
        want.pc = 0;
        have.pc = 0;
        assert_eq!(have, want, "{tag}");
        assert_eq!(memory_bytes(&after), memory_bytes(&expected.guest), "{tag}: memory");
    }
}

#[test]
fn every_kind_the_decoder_produces_agrees_with_the_per_instruction_path() {
    let mut random = Random(SEED);
    let mut hits = [0_u64; 90];
    let mut cpu = cpu_with_window();
    for _ in 0..CASES {
        let word = group_word(&mut random);
        let decoded = decoded(word);
        if decoded.op.kind == Kind::Generic {
            continue;
        }
        let regs = registers(&mut random);
        let mut guest = TestGuest::new();
        fill_memory(&mut guest, &mut random);
        compare(&mut cpu, word, &decoded.op, &regs, &guest, &mut hits);
    }
    let missing: Vec<usize> = hits
        .iter()
        .enumerate()
        .filter(|(index, count)| **count == 0 && !never_decoded(*index))
        .map(|(index, _)| index)
        .collect();
    assert!(missing.is_empty(), "kinds never exercised: {missing:?}");
}

fn never_decoded(index: usize) -> bool {
    index == Kind::BF as usize
        || index == Kind::BlF as usize
        || index == Kind::Goto as usize
        || index == Kind::Generic as usize
}
