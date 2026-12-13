use kwemu_state::{Registers, Vector};

use crate::caps::Caps;
use crate::space::AddressSpace;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Budgets {
    Fixed(u64),
    Cycle(Vec<u64>),
}

impl Budgets {
    #[must_use]
    pub fn at(&self, stop: usize) -> u64 {
        match self {
            Self::Fixed(budget) => *budget,
            Self::Cycle(cycle) => cycle[stop % cycle.len()],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub budget: u64,
    pub pc: Option<u64>,
    pub vectors: Vec<(usize, Vector)>,
    pub nzcv: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub caps: Caps,
    pub threshold: u32,
    pub grow: u32,
    pub warm_tlb: bool,
    pub budgets: Budgets,
    pub interrupt_every: Option<usize>,
    pub epoch_every: Option<usize>,
    pub instruction_cap: u64,
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug)]
pub struct Program {
    pub seed: u64,
    pub code: Vec<u32>,
    pub registers: Registers,
    pub space: AddressSpace,
    pub data_seed: u64,
    pub plan: Plan,
    pub hostile: bool,
}
