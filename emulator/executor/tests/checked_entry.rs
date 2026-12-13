use std::error::Error;

use kwemu_executor::caps::Caps;
use kwemu_executor::drive::execute;
use kwemu_executor::encode::Regs;
use kwemu_executor::encode::branch::{branch, supervisor_call};
use kwemu_executor::encode::integer::{Arith, add_sub_imm};
use kwemu_executor::encode::system::{NOP, SystemRegister, write_system};
use kwemu_executor::encode::vector::crypto_aes;
use kwemu_executor::program::{Budgets, Plan, Program, Step};
use kwemu_executor::space::{AddressSpace, CODE_BASE, DATA_PAGES, PageKind};
use kwemu_executor::worlds::{NativeWorld, WasmWorld, engine};
use kwemu_state::{Registers, Vector};

const PAGE_WORDS: usize = 1024;
const PAGE_WORDS_SIGNED: i64 = 1024;
const PAGE_BYTES: u64 = 4096;
const SENTINEL: Vector = Vector { low: 0x99aa_bbcc_ddee_ff00, high: 0x1122_3344_5566_7788 };

fn step(budget: u64, pc: u64) -> Step {
    Step { budget, pc: Some(pc), vectors: Vec::new(), nzcv: None }
}

fn pages_of_three_members(first: &[u32]) -> Vec<u32> {
    let mut code = vec![NOP; 3 * PAGE_WORDS];
    code[..first.len()].copy_from_slice(first);
    let second = PAGE_WORDS;
    code[second] =
        add_sub_imm(Arith { wide: true, subtract: false, flags: false }, false, 1, Regs::two(0, 0));
    code[second + 1] = branch(false, PAGE_WORDS_SIGNED - 1);
    let third = 2 * PAGE_WORDS;
    code[third] = add_sub_imm(Arith { wide: true, subtract: false, flags: false }, false, 1, Regs::two(1, 1));
    code[third + 1] = branch(false, -PAGE_WORDS_SIGNED - 1);
    code
}

fn run_scenario(caps: Caps, first: &[u32], resume: Step) -> Result<(), Box<dyn Error>> {
    let mut registers = Registers::ZERO;
    registers.pc = CODE_BASE;
    registers.v[1] = Vector::new(7, 9);
    let steps = vec![
        step(first.len() as u64, CODE_BASE),
        step(2, CODE_BASE + PAGE_BYTES),
        step(2, CODE_BASE + 2 * PAGE_BYTES),
        step(first.len() as u64, CODE_BASE),
        resume,
    ];
    let program = Program {
        seed: 0,
        code: pages_of_three_members(first),
        registers,
        space: AddressSpace { data: [PageKind::ReadWrite; DATA_PAGES], writable_code: false },
        data_seed: 1,
        hostile: false,
        plan: Plan {
            caps,
            threshold: 4,
            grow: 1,
            warm_tlb: false,
            budgets: Budgets::Fixed(0),
            interrupt_every: None,
            epoch_every: None,
            instruction_cap: 0,
            steps,
        },
    };
    let mut wasm = WasmWorld::new(&engine()?, caps)?;
    let activity =
        execute(&mut NativeWorld::new(), &mut wasm, &program).map_err(|mismatch| mismatch.to_string())?;
    assert_eq!(activity.members, 3, "the three blocks did not form one region: {activity:?}");
    Ok(())
}

fn resume_at_third_member() -> Step {
    Step {
        budget: 2,
        pc: Some(CODE_BASE + 2 * PAGE_BYTES),
        vectors: vec![(0, SENTINEL)],
        nzcv: Some(0xa000_0000),
    }
}

fn leading_member_with_pending_aes() -> Vec<u32> {
    vec![
        crypto_aes(4, Regs::two(0, 1)),
        write_system(SystemRegister::Fpsr, 0),
        branch(false, PAGE_WORDS_SIGNED - 2),
    ]
}

#[test]
fn a_stop_at_the_next_members_checked_entry_keeps_vector_state_the_previous_member_left_pending()
-> Result<(), Box<dyn Error>> {
    run_scenario(
        Caps { table: false, shared: false, simd: true, tail: false },
        &leading_member_with_pending_aes(),
        resume_at_third_member(),
    )
}

#[test]
fn a_stop_at_the_next_members_checked_entry_after_a_member_that_ends_in_a_generic_call()
-> Result<(), Box<dyn Error>> {
    run_scenario(
        Caps { table: true, shared: false, simd: true, tail: false },
        &leading_member_with_pending_aes(),
        resume_at_third_member(),
    )
}

#[test]
fn a_stop_at_the_next_members_checked_entry_after_lazy_flags_and_a_generic_call() -> Result<(), Box<dyn Error>>
{
    let first = vec![
        add_sub_imm(Arith { wide: true, subtract: true, flags: true }, false, 1, Regs::two(2, 2)),
        crypto_aes(4, Regs::two(0, 1)),
        supervisor_call(0),
        branch(false, PAGE_WORDS_SIGNED - 3),
    ];
    for table in [false, true] {
        run_scenario(
            Caps { table, shared: false, simd: true, tail: false },
            &first,
            resume_at_third_member(),
        )?;
    }
    Ok(())
}
