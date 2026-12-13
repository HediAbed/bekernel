use kwemu_state::frame::{FIRST_VECTOR_SLOT, NZCV_SLOT, ZR_SLOT};
use kwemu_state::isa::Isa;

use super::method;
use super::rng::Rng;
use crate::emit::BUF_SIZE;
use crate::wasm::{BLOCK, IF, LOOP};

pub const FLAG_MEM32: u32 = 1;
pub const FLAG_SHARED: u32 = 2;
pub const FLAG_TABLE: u32 = 4;
pub const FLAG_SIMD: u32 = 8;
const FLAG_BITS: u32 = 4;
pub const FLAG_ISA_SHIFT: u32 = FLAG_BITS;
const ISA_FIELD_MASK: u32 = 0xff;
pub const FLAG_COMBINATIONS: u64 = 1 << FLAG_BITS;

#[must_use]
pub fn isa_of(flags: u32) -> Isa {
    Isa(u64::from((flags >> FLAG_ISA_SHIFT) & ISA_FIELD_MASK))
}

const UNUSED_SLOT: u8 = NZCV_SLOT + 1;
const MAX_RANDOM_CALLS: u64 = 4096;
const FILL_FIRST_ONE_IN: u64 = 8;
const FILL_BACKOFF: u64 = 64;
const SMALL_RANGE: u64 = 256;
const LOCAL_RANGE: u64 = 160;
const LOCAL_SMALL_ONE_IN: u64 = 4;
const VALUE_KINDS: u64 = 4;
const VALUE_BOUNDARY: u64 = 0;
const VALUE_SMALL: u64 = 1;
const VALUE_SHIFTED: u64 = 2;
const BOOLEAN_RANGE: u64 = 2;
const HALVES_PER_VECTOR: u64 = 2;
const BIT_WIDTHS: u64 = 64;
const ALIGNMENTS: u64 = 4;
const SWEEP_FILL: u64 = 24;
const CALL_INDEX_MASK: u64 = 0x7fff_ffff;
const SEQUENCE_SALT: u64 = 0x5eed_0000_0000_0001;
const SWEEP_SALT: u64 = 0x5a17_0000_0000_0003;
const PLAIN_OP: u64 = 1;
const WIDE_LEB: u64 = 300;
const MEM_ACCESS_OPCODES: u64 = 0x40;
const MEM_FIRST_OPCODE: u64 = 0x28;
const LEB_BOUNDARY_METHODS: [u32; 13] = [
    method::ULEB,
    method::SLEB,
    method::K64,
    method::K32,
    method::KF,
    method::GET,
    method::SET,
    method::TEE,
    method::CALL,
    method::VOP,
    method::MEM,
    method::CALL_TABLE,
    method::VLANE,
];
const LONG_PATCH_CALLS: u64 = 3;
const LONG_SPAN: u64 = 20_000;
const FILL_LEVELS: u64 = 13;
const OPEN_KINDS: [u8; 3] = [BLOCK, LOOP, IF];
const BOUNDARIES: [u64; 41] = [
    0,
    1,
    63,
    64,
    65,
    127,
    128,
    129,
    8191,
    8192,
    8193,
    16383,
    16384,
    16385,
    (1 << 21) - 1,
    1 << 21,
    (1 << 28) - 1,
    1 << 28,
    (1 << 31) - 1,
    1 << 31,
    (1 << 32) - 1,
    1 << 32,
    (1 << 35) - 1,
    1 << 35,
    (1 << 42) - 1,
    1 << 42,
    (1 << 49) - 1,
    1 << 49,
    (1 << 56) - 1,
    1 << 56,
    (1 << 62) - 1,
    1 << 62,
    (1 << 63) - 1,
    1 << 63,
    u64::MAX,
    (-64_i64).cast_unsigned(),
    (-65_i64).cast_unsigned(),
    (-8192_i64).cast_unsigned(),
    (-8193_i64).cast_unsigned(),
    i64::MIN.cast_unsigned(),
    i64::MAX.cast_unsigned(),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Call {
    pub method: u32,
    pub a: u64,
    pub b: u64,
    pub c: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub flags: u32,
    pub calls: u64,
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Random,
    LebSweep,
    MethodSweep,
    LongPatch,
    Fill { remaining: u64, then: Then },
}

#[derive(Clone, Copy, Debug)]
enum Then {
    Nothing,
    PlainOp,
    WideLeb,
    Sweep,
}

const DIRECTED_KINDS: [Kind; 7] = [
    Kind::LebSweep,
    Kind::MethodSweep,
    Kind::Fill { remaining: 0, then: Then::Nothing },
    Kind::Fill { remaining: 0, then: Then::PlainOp },
    Kind::Fill { remaining: 1, then: Then::PlainOp },
    Kind::Fill { remaining: 1, then: Then::WideLeb },
    Kind::LongPatch,
];

fn fill_kind(level: u64) -> Kind {
    Kind::Fill { remaining: level + 1, then: Then::Sweep }
}

fn kind_of(case: u64) -> Kind {
    let index = case / FLAG_COMBINATIONS;
    let fixed = DIRECTED_KINDS.len() as u64;
    match usize::try_from(index).ok().and_then(|at| DIRECTED_KINDS.get(at)) {
        Some(kind) => *kind,
        None => fill_kind(index - fixed),
    }
}

#[must_use]
pub fn directed_count() -> u64 {
    (DIRECTED_KINDS.len() as u64 + FILL_LEVELS) * FLAG_COMBINATIONS
}

fn leb_calls() -> u64 {
    BOUNDARIES.len() as u64 * LEB_BOUNDARY_METHODS.len() as u64
}

fn sweep_calls() -> u64 {
    u64::from(method::COUNT)
}

fn kind_calls(kind: Kind) -> u64 {
    match kind {
        Kind::Random => 0,
        Kind::LebSweep => leb_calls(),
        Kind::MethodSweep => sweep_calls(),
        Kind::LongPatch => LONG_PATCH_CALLS,
        Kind::Fill { then, .. } => {
            1 + match then {
                Then::Nothing => 0,
                Then::PlainOp | Then::WideLeb => 1,
                Then::Sweep => sweep_calls(),
            }
        }
    }
}

#[must_use]
pub fn plan_directed(case: u64) -> Plan {
    Plan {
        flags: u32::try_from(case % FLAG_COMBINATIONS).unwrap_or_default(),
        calls: kind_calls(kind_of(case)),
    }
}

#[must_use]
pub fn plan_random(seed: u64) -> Plan {
    let mut rng = Rng::new(seed ^ SEQUENCE_SALT);
    let flags = u32::try_from(rng.below(FLAG_COMBINATIONS)).unwrap_or_default();
    Plan { flags, calls: 1 + rng.below(MAX_RANDOM_CALLS) }
}

fn boundary(rng: &mut Rng) -> u64 {
    let at = usize::try_from(rng.below(BOUNDARIES.len() as u64)).unwrap_or_default();
    BOUNDARIES.get(at).copied().unwrap_or_default()
}

fn value(rng: &mut Rng) -> u64 {
    match rng.below(VALUE_KINDS) {
        VALUE_BOUNDARY => boundary(rng),
        VALUE_SMALL => rng.below(SMALL_RANGE),
        VALUE_SHIFTED => rng.next_u64() >> rng.below(BIT_WIDTHS),
        _ => rng.next_u64(),
    }
}

fn local(rng: &mut Rng) -> u64 {
    if rng.chance(LOCAL_SMALL_ONE_IN) { value(rng) } else { rng.below(LOCAL_RANGE) }
}

fn is_register_method(method: u32) -> bool {
    matches!(
        method,
        method::GET_V
            | method::SET_V
            | method::SET_V64
            | method::SET_VQ
            | method::LOAD_V
            | method::STORE_V
            | method::VLOC
    )
}

fn is_slot_method(method: u32) -> bool {
    matches!(
        method,
        method::SLOT_GET
            | method::SLOT_SET
            | method::LOCAL
            | method::OFF
            | method::IS_V
            | method::XBIT
            | method::VBIT
            | method::RD
            | method::WR
    )
}

fn is_local_method(method: u32) -> bool {
    matches!(method, method::GET | method::SET | method::TEE | method::GET_D | method::GET_S)
}

fn slot(rng: &mut Rng, which: u32) -> u64 {
    let drawn = rng.below(method::SLOT_RANGE);
    if drawn == u64::from(UNUSED_SLOT) || (which == method::LOCAL && drawn == u64::from(ZR_SLOT)) {
        u64::from(NZCV_SLOT)
    } else {
        drawn
    }
}

fn random_call(rng: &mut Rng, which: u32) -> Call {
    let mut call = Call { method: which, a: value(rng), b: value(rng), c: value(rng) };
    if is_slot_method(which) {
        call.a = slot(rng, which);
    } else if is_register_method(which) {
        call.a = rng.below(method::REGISTER_RANGE);
        call.b = rng.below(BOOLEAN_RANGE);
    } else if is_local_method(which) {
        call.a = local(rng);
    }
    match which {
        method::SET_SCALAR => {
            call.a = u64::from(FIRST_VECTOR_SLOT) + HALVES_PER_VECTOR * rng.below(method::REGISTER_RANGE);
        }
        method::ABC => {
            call.a = rng.below(method::SLOT_RANGE);
            call.b = rng.below(method::SLOT_RANGE);
            call.c = rng.below(method::SLOT_RANGE);
        }
        method::MEM => {
            call.a = MEM_FIRST_OPCODE + rng.below(MEM_ACCESS_OPCODES);
            call.b = rng.below(ALIGNMENTS);
        }
        method::OPEN => call.a = open_kind(rng),
        method::CALL_TABLE => call.a &= CALL_INDEX_MASK,
        method::FILL => call.a = rng.below(SWEEP_FILL),
        _ => {}
    }
    call
}

fn open_kind(rng: &mut Rng) -> u64 {
    let at = usize::try_from(rng.below(OPEN_KINDS.len() as u64)).unwrap_or_default();
    OPEN_KINDS.get(at).copied().map_or(0, u64::from)
}

fn random_method(rng: &mut Rng) -> u32 {
    let drawn = u32::try_from(rng.below(u64::from(method::COUNT) - 1)).unwrap_or_default();
    if drawn >= method::FILL { drawn + 1 } else { drawn }
}

fn fill_call(remaining: u64) -> Call {
    Call { method: method::FILL, a: BUF_SIZE as u64 - remaining, b: 0, c: 0 }
}

fn sweep_call(index: u64) -> Call {
    let mut rng = Rng::new(index ^ SWEEP_SALT);
    random_call(&mut rng, u32::try_from(index % sweep_calls()).unwrap_or_default())
}

fn leb_call(index: u64) -> Call {
    let methods = LEB_BOUNDARY_METHODS.len() as u64;
    let at = usize::try_from(index / methods).unwrap_or_default();
    let which = usize::try_from(index % methods).unwrap_or_default();
    let v = BOUNDARIES.get(at).copied().unwrap_or_default();
    let which = LEB_BOUNDARY_METHODS.get(which).copied().unwrap_or_default();
    match which {
        method::MEM => Call { method: which, a: MEM_FIRST_OPCODE, b: v, c: v },
        method::CALL_TABLE => Call { method: which, a: v & CALL_INDEX_MASK, b: 0, c: 0 },
        _ => Call { method: which, a: v, b: v, c: 0 },
    }
}

fn long_patch_call(index: u64) -> Call {
    match index {
        0 => Call { method: method::RESERVE, a: 0, b: 0, c: 0 },
        1 => Call { method: method::FILL, a: LONG_SPAN, b: PLAIN_OP, c: 0 },
        _ => Call { method: method::PATCH, a: 0, b: 0, c: 0 },
    }
}

fn fill_then(then: Then, index: u64) -> Call {
    match then {
        Then::Nothing => Call::default(),
        Then::PlainOp => Call { method: method::OP, a: PLAIN_OP, b: 0, c: 0 },
        Then::WideLeb => Call { method: method::ULEB, a: WIDE_LEB, b: 0, c: 0 },
        Then::Sweep => sweep_call(index),
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Stream {
    kind: Kind,
    rng: Rng,
    index: u64,
}

impl Stream {
    #[must_use]
    pub const fn random(seed: u64) -> Self {
        Self { kind: Kind::Random, rng: Rng::new(seed), index: 0 }
    }

    #[must_use]
    pub fn directed(case: u64) -> Self {
        Self { kind: kind_of(case), rng: Rng::new(case), index: 0 }
    }

    pub fn next_call(&mut self) -> Call {
        let index = self.index;
        self.index += 1;
        match self.kind {
            Kind::Random => self.next_random(index),
            Kind::LebSweep => leb_call(index),
            Kind::MethodSweep => sweep_call(index),
            Kind::LongPatch => long_patch_call(index),
            Kind::Fill { remaining, .. } if index == 0 => fill_call(remaining),
            Kind::Fill { then, .. } => fill_then(then, index - 1),
        }
    }

    fn next_random(&mut self, index: u64) -> Call {
        if index == 0 && self.rng.chance(FILL_FIRST_ONE_IN) {
            return fill_call(self.rng.below(FILL_BACKOFF));
        }
        let which = random_method(&mut self.rng);
        random_call(&mut self.rng, which)
    }
}
