use crate::caps::Caps;
use crate::program::{Budgets, Plan};
use crate::rng::{Rng, Span};
use crate::space::{AddressSpace, DATA_PAGES, PageKind};

const THRESHOLDS: [u32; 6] = [1, 1, 1, 2, 3, 6];
const GROWS: [u32; 4] = [1, 1, 2, 4];
const SINGLE_BUDGETS: Span = Span::new(1, 99);
const CYCLE_LENGTH: Span = Span::new(2, 4);
const INSTRUCTION_CAP: Span = Span::new(150, 450);
const COLD_ONE_IN: u64 = 4;
const HOSTILE_ONE_IN: u64 = 4;
const WRITABLE_CODE_ONE_IN: u64 = 4;
const INTERRUPT_ONE_IN: u64 = 6;
const EPOCH_ONE_IN: u64 = 6;
const INTERRUPT_EVERY: Span = Span::new(2, 9);
const ALIAS_ONE_IN: u64 = 4;
const ALIAS_PAGE: usize = DATA_PAGES - 2;
const GUARANTEED_WRITABLE: usize = 4;

#[derive(Clone, Copy, Debug)]
enum Schedule {
    Single,
    Cycle,
    Unbounded,
}

const SCHEDULES: [(Schedule, u32); 3] =
    [(Schedule::Single, 1), (Schedule::Cycle, 1), (Schedule::Unbounded, 2)];
const TAIL_KINDS: [PageKind; 3] = [PageKind::ReadOnly, PageKind::Unmapped, PageKind::ReadWrite];

#[must_use]
pub fn is_hostile(rng: &mut Rng) -> bool {
    rng.chance(HOSTILE_ONE_IN)
}

#[must_use]
pub fn address_space(rng: &mut Rng, hostile: bool) -> AddressSpace {
    let mut data = [PageKind::ReadWrite; DATA_PAGES];
    if !hostile {
        return AddressSpace { data, writable_code: false };
    }
    for kind in &mut data[GUARANTEED_WRITABLE..] {
        *kind = rng.pick(&TAIL_KINDS);
    }
    if rng.chance(ALIAS_ONE_IN) {
        data[ALIAS_PAGE] = PageKind::CodeAlias;
    }
    AddressSpace { data, writable_code: rng.chance(WRITABLE_CODE_ONE_IN) }
}

fn budgets(rng: &mut Rng, cap: u64) -> Budgets {
    match rng.weighted(&SCHEDULES) {
        Schedule::Single => Budgets::Fixed(u64::from(rng.within(SINGLE_BUDGETS))),
        Schedule::Cycle => {
            let length = rng.within(CYCLE_LENGTH);
            Budgets::Cycle((0..length).map(|_| u64::from(rng.within(SINGLE_BUDGETS))).collect())
        }
        Schedule::Unbounded => Budgets::Fixed(cap),
    }
}

#[must_use]
pub fn of(rng: &mut Rng, caps: Caps) -> Plan {
    let cap = u64::from(rng.within(INSTRUCTION_CAP));
    Plan {
        caps,
        threshold: rng.pick(&THRESHOLDS),
        grow: rng.pick(&GROWS),
        warm_tlb: !rng.chance(COLD_ONE_IN),
        budgets: budgets(rng, cap),
        interrupt_every: rng.chance(INTERRUPT_ONE_IN).then(|| rng.within(INTERRUPT_EVERY) as usize),
        epoch_every: rng.chance(EPOCH_ONE_IN).then(|| rng.within(INTERRUPT_EVERY) as usize),
        instruction_cap: cap,
        steps: Vec::new(),
    }
}
