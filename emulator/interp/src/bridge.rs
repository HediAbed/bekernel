#![expect(clippy::inline_always)]

use kwemu_exec::{Completion, Context, Group, exec_group, route};
use kwemu_mmu::{Cpu, Host, Mmu};
use kwemu_state::Registers;

use crate::coherence::{EpochCell, ic_ivau};
use crate::exec_memory::ExecMemory;

#[inline(always)]
fn run_group<H: Host>(
    group: Group,
    word: u32,
    regs: &mut Registers,
    memory: &mut ExecMemory<'_, H>,
    (hart, private): (&mut kwemu_state::Hart, &mut kwemu_state::A64Private),
) -> Completion {
    let mut context = Context { regs, hart, private, memory };
    exec_group::<_, Completion>(&mut context, group, word)
}

const fn every_group_but_unallocated() -> u32 {
    let mut mask = 0_u32;
    let mut index = 0;
    while index < Group::ALL.len() {
        if Group::ALL[index] as u32 != Group::Unallocated as u32 {
            mask |= 1_u32.wrapping_shl(Group::ALL[index] as u32);
        }
        index += 1;
    }
    mask
}

const _: () = assert!(kwemu_exec::families::ported_groups() == every_group_but_unallocated());

macro_rules! group_function {
    ($name:ident, $group:expr) => {
        #[inline(never)]
        fn $name<H: Host>(
            word: u32,
            regs: &mut Registers,
            host: &mut H,
            cpu: &mut Cpu,
        ) -> (Completion, Option<u64>) {
            let mut memory = ExecMemory::new(Mmu::new(&cpu.head, &mut cpu.front, &mut cpu.tail.chain, host));
            let completion = run_group($group, word, regs, &mut memory, (&mut cpu.hart, &mut cpu.tail.a64));
            (completion, memory.invalidated())
        }
    };
}

group_function!(unallocated, Group::Unallocated);
group_function!(dp_imm, Group::DpImm);
group_function!(branch, Group::Branch);
group_function!(ldst, Group::Ldst);
group_function!(simd_ldst, Group::SimdLdst);
group_function!(dp_reg, Group::DpReg);
group_function!(fp, Group::Fp);
group_function!(simd_move, Group::SimdMove);
group_function!(simd_arith, Group::SimdArith);
group_function!(crypto, Group::Crypto);

pub fn exec_word<H: Host>(
    epoch: &EpochCell,
    host: &mut H,
    cpu: &mut Cpu,
    regs: &mut Registers,
    word: u32,
) -> Completion {
    let (completion, invalidated) = match route(word) {
        Group::Unallocated => unallocated(word, regs, host, cpu),
        Group::DpImm => dp_imm(word, regs, host, cpu),
        Group::Branch => branch(word, regs, host, cpu),
        Group::Ldst => ldst(word, regs, host, cpu),
        Group::SimdLdst => simd_ldst(word, regs, host, cpu),
        Group::DpReg => dp_reg(word, regs, host, cpu),
        Group::Fp => fp(word, regs, host, cpu),
        Group::SimdMove => simd_move(word, regs, host, cpu),
        Group::SimdArith => simd_arith(word, regs, host, cpu),
        Group::Crypto => crypto(word, regs, host, cpu),
    };
    if let Some(address) = invalidated {
        ic_ivau(epoch, host, cpu, address);
    }
    completion
}
