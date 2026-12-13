use kwemu_decode::{Kind, Op};
use kwemu_state::frame::SP_SLOT;
use kwemu_state::layout::values::MAX_BLOCK;

use crate::dispatch::{Family, Generics, calls_out, family, usage};
use crate::families::access::{Addressing, addressing, bytes, is_store, written_back};
use crate::locals::N_CACHE;
use crate::usage::xbit;

pub const MAX_SPAN_BYTES: i64 = 256;
const PLANNED_OPS: usize = MAX_BLOCK;
const MIN_ACCESSES: usize = 2;
const SLOT_FREE: usize = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Alone,
    Anchor { slot: u8, start: i32, span: u16, at: u16, write: bool },
    Shared { slot: u8, at: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Other,
    Barrier,
    Load,
    Store,
}

#[derive(Clone, Copy, Debug)]
struct Access {
    base: u8,
    offset: i64,
    size: i64,
    write: bool,
}

#[derive(Clone, Copy, Debug)]
struct Fact {
    writes: u32,
    offset: i32,
    size: u16,
    base: u8,
    shape: Shape,
}

const NO_FACT: Fact = Fact { writes: 0, offset: 0, size: 0, base: 0, shape: Shape::Other };

impl Fact {
    fn access(&self) -> Option<Access> {
        let write = match self.shape {
            Shape::Load => false,
            Shape::Store => true,
            Shape::Other | Shape::Barrier => return None,
        };
        Some(Access { base: self.base, offset: i64::from(self.offset), size: i64::from(self.size), write })
    }
}

fn shape_of(g: &Generics, op: &Op) -> Shape {
    if calls_out(g, op) {
        Shape::Barrier
    } else if family(op.kind) != Family::Mem {
        Shape::Other
    } else if is_store(op.kind) {
        Shape::Store
    } else {
        Shape::Load
    }
}

fn placed(op: &Op) -> Option<(i32, u16)> {
    let Addressing::Offset(offset) = addressing(op) else {
        return None;
    };
    if xbit(op.b) == 0 || op.b == SP_SLOT {
        return None;
    }
    Some((i32::try_from(offset.cast_signed()).ok()?, u16::try_from(bytes(op)).ok()?))
}

fn fact_of(g: &Generics, op: &Op) -> Fact {
    let fact = Fact { writes: usage(g, op).write, shape: shape_of(g, op), ..NO_FACT };
    match fact.shape {
        Shape::Load | Shape::Store => match placed(op) {
            Some((offset, size)) => Fact { offset, size, base: op.b, ..fact },
            None => Fact { shape: Shape::Other, ..fact },
        },
        Shape::Other | Shape::Barrier => fact,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Effect {
    Keeps,
    Moves(i64),
    Clobbers,
}

fn effect(fact: &Fact, op: &Op, base: u8) -> Effect {
    if fact.writes & xbit(base) == 0 {
        return Effect::Keeps;
    }
    if let Some(step) = written_back(op).filter(|_| op.b == base) {
        return Effect::Moves(step);
    }
    if op.kind == Kind::AddI && op.a == base && op.b == base && op.d == 0 {
        return Effect::Moves(op.imm.cast_signed());
    }
    Effect::Clobbers
}

#[derive(Clone, Copy, Debug)]
struct Cluster {
    rel: [Option<i16>; PLANNED_OPS],
    low: i64,
    high: i64,
    count: usize,
    last: usize,
    write: bool,
}

impl Cluster {
    fn open(head: usize, access: &Access) -> Self {
        let mut rel = [None; PLANNED_OPS];
        if let Some(cell) = rel.get_mut(head) {
            *cell = Some(0);
        }
        Self { rel, low: 0, high: access.size, count: 1, last: head, write: access.write }
    }

    fn take(&mut self, at: usize, rel: i64, access: &Access) {
        let low = self.low.min(rel);
        let high = self.high.max(rel.saturating_add(access.size));
        let Ok(stored) = i16::try_from(rel) else {
            return;
        };
        if high.saturating_sub(low) > MAX_SPAN_BYTES {
            return;
        }
        let Some(cell) = self.rel.get_mut(at) else {
            return;
        };
        *cell = Some(stored);
        self.low = low;
        self.high = high;
        self.count += 1;
        self.last = at;
        self.write |= access.write;
    }

    fn span(&self) -> Option<u16> {
        u16::try_from(self.high - self.low).ok()
    }

    fn offset_of(&self, rel: i16) -> Option<u16> {
        u16::try_from(i64::from(rel) - self.low).ok()
    }
}

fn joins(fact: &Fact, role: Role, head: &Access) -> Option<Access> {
    fact.access().filter(|access| access.base == head.base && role == Role::Alone)
}

fn walk(facts: &[Fact], ops: &[Op], roles: &[Role], head: usize, first: &Access) -> Cluster {
    let mut cluster = Cluster::open(head, first);
    let mut delta = 0_i64;
    for (at, (fact, op)) in facts.iter().zip(ops).enumerate().skip(head) {
        if at > head && fact.shape == Shape::Barrier {
            break;
        }
        let role = roles.get(at).copied().unwrap_or(Role::Alone);
        if let Some(access) = joins(fact, role, first).filter(|_| at > head) {
            let rel = delta.saturating_add(access.offset).saturating_sub(first.offset);
            cluster.take(at, rel, &access);
        }
        match effect(fact, op, first.base) {
            Effect::Keeps => {}
            Effect::Moves(step) => delta = delta.saturating_add(step),
            Effect::Clobbers => break,
        }
    }
    cluster
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spans {
    roles: [Role; PLANNED_OPS],
    free_from: [usize; N_CACHE],
}

impl Spans {
    #[must_use]
    pub const fn new() -> Self {
        Self { roles: [Role::Alone; PLANNED_OPS], free_from: [SLOT_FREE; N_CACHE] }
    }

    #[must_use]
    pub fn role(&self, k: usize) -> Role {
        self.roles.get(k).copied().unwrap_or(Role::Alone)
    }

    pub fn plan(&mut self, g: &Generics, ops: &[Op]) {
        *self = Self::new();
        let planned = ops.get(..ops.len().min(PLANNED_OPS)).unwrap_or_default();
        let mut facts = [NO_FACT; PLANNED_OPS];
        for (fact, op) in facts.iter_mut().zip(planned) {
            *fact = fact_of(g, op);
        }
        let facts = facts.get(..planned.len()).unwrap_or_default();
        for (head, fact) in facts.iter().enumerate() {
            if let Some(first) = fact.access().filter(|_| self.role(head) == Role::Alone) {
                self.cluster(facts, planned, head, &first);
            }
        }
    }

    fn free_slot(&self, at: usize) -> Option<usize> {
        self.free_from.iter().position(|&from| from <= at)
    }

    fn cluster(&mut self, facts: &[Fact], ops: &[Op], head: usize, first: &Access) {
        let Some(slot) = self.free_slot(head) else {
            return;
        };
        let found = walk(facts, ops, &self.roles, head, first);
        if found.count >= MIN_ACCESSES {
            self.commit(slot, head, first, &found);
        }
    }

    fn commit(&mut self, slot: usize, head: usize, first: &Access, found: &Cluster) {
        let (Some(span), Ok(slot_id), Ok(start), Ok(head_at)) = (
            found.span(),
            u8::try_from(slot),
            i32::try_from(first.offset.saturating_add(found.low)),
            u16::try_from(-found.low),
        ) else {
            return;
        };
        for (at, (role, rel)) in self.roles.iter_mut().zip(found.rel).enumerate() {
            let Some(rel) = rel else {
                continue;
            };
            if at == head {
                *role = Role::Anchor { slot: slot_id, start, span, at: head_at, write: found.write };
            } else if let Some(offset) = found.offset_of(rel) {
                *role = Role::Shared { slot: slot_id, at: offset };
            }
        }
        if let Some(from) = self.free_from.get_mut(slot) {
            *from = found.last + 1;
        }
    }
}

impl Default for Spans {
    fn default() -> Self {
        Self::new()
    }
}
