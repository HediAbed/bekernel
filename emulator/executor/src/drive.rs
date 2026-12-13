use std::collections::BTreeMap;
use std::fmt;

use kwemu_interp::guest::Guest;
use kwemu_interp::jit::JitPolicy;
use kwemu_interp::run;
use kwemu_jit::pool::Settings;
use kwemu_mmu::{Cpu, Event, NoJit};
use kwemu_state::{INSTRUCTION_BYTES, Registers, TrapKind};

use crate::abi::Parts;
use crate::diff::{Difference, compare};
use crate::guest::FlatGuest;
use crate::machine::{install, set_interrupt, start_cpu, warm_tlb};
use crate::program::{Budgets, Plan, Program, Step};
use crate::space::PageKind;
use crate::wasm::Observed;
use crate::worlds::{NativeWorld, WasmWorld};

const MAX_STOPS: usize = 4096;
const SMALL_BUDGET_LIMIT: u64 = 100;
const FAULT_KIND: u32 = TrapKind::Fault as u32;
const BUDGET_KIND: u32 = TrapKind::Budget as u32;
const SYSCALL_KIND: u32 = TrapKind::Syscall as u32;
const INTERRUPT_KIND: u32 = TrapKind::Interrupt as u32;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Activity {
    pub ends: BTreeMap<u32, u64>,
    pub variants: BTreeMap<&'static str, u64>,
    pub causes: BTreeMap<String, u64>,
    pub translated: BTreeMap<String, u64>,
    pub compiled_instructions: u64,
    pub ended: u32,
    pub event: Event,
    pub stops: usize,
    pub instructions: u64,
    pub compiles: u64,
    pub entries: u64,
    pub handbacks: u64,
    pub members: u64,
    pub grows: u64,
    pub exit_grows: u64,
    pub skips: u64,
    pub checks: u64,
    pub shared: u64,
    pub direct_hops: u64,
    pub dispatched_hops: u64,
    pub chain_hits: u64,
    pub chain_misses: u64,
}

impl Activity {
    pub fn add(&mut self, other: Self) {
        for (kind, count) in other.ends {
            *self.ends.entry(kind).or_default() += count;
        }
        for (variant, count) in other.variants {
            *self.variants.entry(variant).or_default() += count;
        }
        for (label, count) in other.translated {
            *self.translated.entry(label).or_default() += count;
        }
        for (cause, count) in other.causes {
            *self.causes.entry(cause).or_default() += count;
        }
        self.stops += other.stops;
        self.compiled_instructions += other.compiled_instructions;
        self.instructions += other.instructions;
        self.compiles += other.compiles;
        self.entries += other.entries;
        self.handbacks += other.handbacks;
        self.members += other.members;
        self.grows += other.grows;
        self.exit_grows += other.exit_grows;
        self.skips += other.skips;
        self.checks += other.checks;
        self.shared += other.shared;
        self.direct_hops += other.direct_hops;
        self.dispatched_hops += other.dispatched_hops;
        self.chain_hits += other.chain_hits;
        self.chain_misses += other.chain_misses;
    }
}

#[derive(Clone, Debug)]
pub struct Mismatch {
    pub stop: usize,
    pub budget: u64,
    pub difference: Difference,
}

impl fmt::Display for Mismatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "stop {} (budget {}): {}", self.stop, self.budget, self.difference)
    }
}

fn variants_of(program: &Program) -> BTreeMap<&'static str, u64> {
    let plan = &program.plan;
    let kinds = &program.space.data;
    let flags = [
        ("programs", true),
        ("hostile", program.hostile),
        ("cold TLB", !plan.warm_tlb),
        ("writable code", program.space.writable_code),
        ("unmapped data page", kinds.contains(&PageKind::Unmapped)),
        ("read-only data page", kinds.contains(&PageKind::ReadOnly)),
        ("data page aliasing code", kinds.contains(&PageKind::CodeAlias)),
        ("interrupt every few runs", plan.interrupt_every.is_some()),
        ("epoch bump every few runs", plan.epoch_every.is_some()),
        ("budget below 100", !matches!(plan.budgets, Budgets::Fixed(budget) if budget >= SMALL_BUDGET_LIMIT)),
    ];
    flags.into_iter().filter(|(_, present)| *present).map(|(name, _)| (name, 1)).collect()
}

fn activity_of(cpu: &Cpu, program: &Program, stops: usize, ended: u32, observed: Observed) -> Activity {
    let jit = &cpu.tail.jit;
    Activity {
        ends: BTreeMap::from([(ended, 1)]),
        variants: variants_of(program),
        causes: observed.handbacks,
        translated: observed.translated,
        compiled_instructions: observed.retired,
        ended,
        event: cpu.head.ev,
        stops,
        instructions: cpu.head.icount,
        compiles: jit.compiles,
        entries: jit.entries,
        handbacks: jit.handbacks,
        members: jit.members_total,
        grows: jit.grows,
        exit_grows: jit.exit_grows,
        skips: jit.skips,
        checks: cpu.tail.counters.mem_checks,
        shared: cpu.tail.counters.mem_shared,
        direct_hops: cpu.tail.counters.hops_direct,
        dispatched_hops: cpu.tail.counters.hops_dispatched,
        chain_hits: cpu.tail.counters.chain_hits,
        chain_misses: cpu.tail.counters.chain_misses,
    }
}

fn run_once<G: Guest, J: JitPolicy>(guest: &mut G, jit: &mut J, parts: &mut Parts<'_>, budget: u64) -> u32 {
    parts.cpu.head.budget = budget;
    run(guest, jit, parts.cpu, parts.regs)
}

fn finished(plan: &Plan, stop: usize, kind: u32, instructions: u64) -> bool {
    if !plan.steps.is_empty() {
        return stop >= plan.steps.len() || !continues(kind);
    }
    !continues(kind) || instructions >= plan.instruction_cap || stop >= MAX_STOPS
}

fn apply(machines: &mut [&mut Registers], step: &Step) {
    for regs in machines {
        if let Some(pc) = step.pc {
            regs.pc = pc;
        }
        if let Some(nzcv) = step.nzcv {
            regs.nzcv = nzcv;
        }
        for (index, vector) in &step.vectors {
            regs.v[*index] = *vector;
        }
    }
}

fn skip_instruction(regs: &mut Registers) {
    regs.pc = regs.pc.wrapping_add(INSTRUCTION_BYTES);
}

fn continues(kind: u32) -> bool {
    matches!(kind, BUDGET_KIND | SYSCALL_KIND | FAULT_KIND | INTERRUPT_KIND)
}

pub fn execute(
    native: &mut NativeWorld,
    wasm: &mut WasmWorld,
    program: &Program,
) -> Result<Activity, Mismatch> {
    native.reset();
    wasm.reset().map_err(|error| Mismatch {
        stop: 0,
        budget: 0,
        difference: Difference::Trap(vec![format!("{error:#}")]),
    })?;
    let mut executor = wasm.executor();
    let plan = &program.plan;
    let settings = Settings { threshold: plan.threshold, grow: plan.grow };
    let mut left = native.parts();
    let mut right = wasm.parts();
    install(&mut left, program);
    install(&mut right, program);
    start_cpu(&mut NoJit, left.epoch, left.cpu);
    start_cpu(&mut executor, right.epoch, right.cpu);
    executor.init(right.cpu, settings);
    if plan.warm_tlb {
        warm_tlb(left.cpu);
        warm_tlb(right.cpu);
    }
    let mut interpreter = FlatGuest::new(left.epoch, NoJit);
    let mut compiled = FlatGuest::new(right.epoch, executor.clone());
    let mut stop = 0;
    loop {
        let scripted = plan.steps.get(stop);
        if let Some(step) = scripted {
            apply(&mut [&mut *left.regs, &mut *right.regs], step);
        }
        let interrupt = plan.interrupt_every.is_some_and(|every| stop % every == every - 1);
        let budget = scripted.map_or_else(|| plan.budgets.at(stop), |step| step.budget);
        if plan.epoch_every.is_some_and(|every| stop % every == every - 1) {
            let _ = (left.epoch.bump(), right.epoch.bump());
        }
        set_interrupt(left.ram, interrupt);
        set_interrupt(right.ram, interrupt);
        let kinds = (
            run_once(&mut interpreter, &mut NoJit, &mut left, budget),
            run_once(&mut compiled, &mut executor, &mut right, budget),
        );
        let failures = executor.take_failures();
        if !failures.is_empty() {
            return Err(Mismatch { stop, budget, difference: Difference::Trap(failures) });
        }
        if let Some(difference) = compare(&left, &right, kinds) {
            return Err(Mismatch { stop, budget, difference });
        }
        stop += 1;
        let done = finished(plan, stop, kinds.0, left.cpu.head.icount);
        if kinds.0 == FAULT_KIND {
            skip_instruction(left.regs);
            skip_instruction(right.regs);
        }
        if done {
            return Ok(activity_of(right.cpu, program, stop, kinds.0, executor.take_observed()));
        }
    }
}
