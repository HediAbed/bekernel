use std::error::Error;

use kwemu_executor::caps::Caps;
use kwemu_executor::drive::{Activity, execute};
use kwemu_executor::program::{Budgets, Plan, Program, Step};
use kwemu_executor::space::{AddressSpace, CODE_BASE, DATA_PAGES, PageKind, data_page};
use kwemu_executor::worlds::{NativeWorld, WasmWorld, engine};
use kwemu_state::Registers;

pub const UNBOUNDED: u64 = 1 << 16;
pub const CAPS: [Caps; 3] = [
    Caps { table: true, shared: true, simd: true, tail: true },
    Caps { table: true, shared: false, simd: true, tail: false },
    Caps { table: false, shared: false, simd: false, tail: false },
];
const SAMPLED_BUDGETS: [u64; 6] = [1, 2, 5, 16, 64, UNBOUNDED];
const COARSE_BUDGETS: [u64; 3] = [1, 3, UNBOUNDED];
const POLICIES: [(u32, u32); 2] = [(1, 1), (3, 2)];
const DATA_SEED: u64 = 1;
const DEFAULT_INSTRUCTION_CAP: u64 = 400;
const SEEDED_REGISTERS: usize = 8;
const SEED_ROTATION: u32 = 7;
const SEED_VALUE: u64 = 0x0123_4567_89ab_cdef;

pub struct Scenario {
    pub name: String,
    pub code: Vec<u32>,
    pub registers: Registers,
    pub space: AddressSpace,
    pub instruction_cap: u64,
    pub interrupt_every: Option<usize>,
    pub steps: Vec<Step>,
}

impl Scenario {
    pub fn new(name: impl Into<String>, code: Vec<u32>) -> Self {
        let mut registers = Registers::ZERO;
        registers.pc = CODE_BASE;
        registers.sp = data_page(1) + 2048;
        for (index, register) in (0_u32..).zip(registers.x.iter_mut().take(SEEDED_REGISTERS)) {
            *register = SEED_VALUE.rotate_left(index * SEED_ROTATION) ^ u64::from(index);
        }
        Self {
            name: name.into(),
            code,
            registers,
            space: AddressSpace { data: [PageKind::ReadWrite; DATA_PAGES], writable_code: false },
            instruction_cap: DEFAULT_INSTRUCTION_CAP,
            interrupt_every: None,
            steps: Vec::new(),
        }
    }

    pub fn with_register(mut self, index: usize, value: u64) -> Self {
        self.registers.x[index] = value;
        self
    }

    pub fn with_page(mut self, index: usize, kind: PageKind) -> Self {
        self.space.data[index] = kind;
        self
    }

    pub fn with_instruction_cap(mut self, cap: u64) -> Self {
        self.instruction_cap = cap;
        self
    }

    pub fn with_interrupt_every(mut self, every: usize) -> Self {
        self.interrupt_every = Some(every);
        self
    }

    pub fn with_steps(mut self, steps: Vec<Step>) -> Self {
        self.steps = steps;
        self
    }
}

#[derive(Clone, Debug)]
pub struct Matrix {
    pub budgets: Vec<u64>,
    pub warm: Vec<bool>,
    pub policies: Vec<(u32, u32)>,
}

impl Matrix {
    pub fn sampled() -> Self {
        Self { budgets: SAMPLED_BUDGETS.to_vec(), warm: vec![true, false], policies: POLICIES.to_vec() }
    }

    pub fn every_budget() -> Self {
        Self {
            budgets: (1..=99).chain([UNBOUNDED]).collect(),
            warm: vec![true, false],
            policies: vec![POLICIES[0]],
        }
    }

    pub fn coarse() -> Self {
        Self { budgets: COARSE_BUDGETS.to_vec(), warm: vec![true, false], policies: vec![POLICIES[0]] }
    }

    pub fn unbounded() -> Self {
        Self { budgets: vec![UNBOUNDED], warm: vec![true], policies: vec![POLICIES[0]] }
    }
}

fn program_of(scenario: &Scenario, plan: Plan) -> Program {
    Program {
        seed: 0,
        code: scenario.code.clone(),
        registers: scenario.registers,
        space: scenario.space,
        data_seed: DATA_SEED,
        plan,
        hostile: false,
    }
}

fn plan_of(scenario: &Scenario, caps: Caps, budget: u64, warm: bool, policy: (u32, u32)) -> Plan {
    Plan {
        caps,
        threshold: policy.0,
        grow: policy.1,
        warm_tlb: warm,
        budgets: Budgets::Fixed(budget),
        interrupt_every: scenario.interrupt_every,
        epoch_every: None,
        instruction_cap: scenario.instruction_cap,
        steps: scenario.steps.clone(),
    }
}

pub fn check_all(scenarios: &[Scenario], matrix: &Matrix) -> Result<Activity, Box<dyn Error>> {
    check_with(&CAPS, scenarios, matrix)
}

pub fn check_with(
    all_caps: &[Caps],
    scenarios: &[Scenario],
    matrix: &Matrix,
) -> Result<Activity, Box<dyn Error>> {
    let engine = engine()?;
    let mut native = NativeWorld::new();
    let mut total = Activity::default();
    for &caps in all_caps {
        let mut wasm = WasmWorld::new(&engine, caps)?;
        for scenario in scenarios {
            for &budget in &matrix.budgets {
                for &warm in &matrix.warm {
                    for &policy in &matrix.policies {
                        let program = program_of(scenario, plan_of(scenario, caps, budget, warm, policy));
                        match execute(&mut native, &mut wasm, &program) {
                            Ok(activity) => total.add(activity),
                            Err(mismatch) => {
                                return Err(format!(
                                    "{} with {caps:?}, budget {budget}, warm {warm}, policy {policy:?}: {mismatch}",
                                    scenario.name
                                )
                                .into());
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(total)
}
