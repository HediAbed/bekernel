use kwemu_decode::{Kind, Op, load_into_zero};
use kwemu_state::isa::Isa;

use crate::control::{CODE_SIDE, INSTRUCTION_BYTES};
use crate::emit::Emit;
use crate::families::vec::{self, Ext as VecExt};
use crate::families::{alu, atomic, bits, branch, generic_fast, mem};
use crate::flags::{self, Flags};
use crate::kills::Kills;
use crate::locals::{L_CPU, L_T, L_X};
use crate::placement::Placement;
use crate::prologue::{epilogue, prologue};
use crate::spans::Spans;
use crate::usage::{At, Use};
use crate::wasm::{I32_EQZ, I64_EQ, I64_EQZ, IF, VOID_T};

const HAND_BACK_RESULT: u64 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Alu,
    Bits,
    Mem,
    Branch,
    Generic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenericClass {
    Call,
    XzrLoad,
    Fast,
    Atomic,
    Vector,
}

#[derive(Clone, Copy, Debug)]
pub enum GenericForm {
    Call,
    ZeroLoad(Op),
    Fast(generic_fast::Fast),
    Atomic(atomic::A),
    Vector(vec::kind::V),
}

impl GenericForm {
    #[must_use]
    pub const fn class(&self) -> GenericClass {
        match self {
            Self::Call => GenericClass::Call,
            Self::ZeroLoad(_) => GenericClass::XzrLoad,
            Self::Fast(_) => GenericClass::Fast,
            Self::Atomic(_) => GenericClass::Atomic,
            Self::Vector(_) => GenericClass::Vector,
        }
    }
}

fn zero_load_word(word: u32, pc: u64) -> Option<Op> {
    load_into_zero(word, pc).filter(mem::supported)
}

#[must_use]
pub fn generic_form(aux: u32, imm: u64, simd: bool) -> GenericForm {
    if let Some(fast) = generic_fast::decode(aux) {
        GenericForm::Fast(fast)
    } else if let Some(form) = atomic::decode(aux) {
        GenericForm::Atomic(form)
    } else if let Some(load) = zero_load_word(aux, imm) {
        GenericForm::ZeroLoad(load)
    } else if let Some(form) = vec::decode(simd, aux) {
        GenericForm::Vector(form)
    } else {
        GenericForm::Call
    }
}

#[must_use]
pub fn native_class(aux: u32, imm: u64, simd: bool) -> GenericClass {
    generic_form(aux, imm, simd).class()
}

#[derive(Clone, Copy, Debug)]
pub struct Generics {
    pub table_ok: bool,
    pub simd: bool,
    pub address: u64,
    pub isa: Isa,
}

impl Generics {
    pub const NONE: Self = Self { table_ok: false, simd: false, address: 0, isa: Isa(0) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmitExt {
    pub locals_at: usize,
    pub stale: bool,
    pub alu: Flags,
    pub vec: VecExt,
    pub spans: Spans,
    pub checks: u32,
    pub shared: u32,
    pub direct_hops: u32,
    pub dispatched_hops: u32,
}

impl EmitExt {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            locals_at: 0,
            stale: false,
            alu: Flags::new(),
            vec: VecExt::new(),
            spans: Spans::new(),
            checks: 0,
            shared: 0,
            direct_hops: 0,
            dispatched_hops: 0,
        }
    }
}

impl Default for EmitExt {
    fn default() -> Self {
        Self::new()
    }
}

#[must_use]
pub const fn family(kind: Kind) -> Family {
    match kind {
        Kind::Nop
        | Kind::Movi
        | Kind::Movk
        | Kind::Mov
        | Kind::AddI
        | Kind::AddsI
        | Kind::LogicI
        | Kind::AndsI
        | Kind::AddsubR
        | Kind::AddsubsR
        | Kind::AddRr
        | Kind::AddsRr
        | Kind::LogicR
        | Kind::LogicRor
        | Kind::AndsR
        | Kind::Csel
        | Kind::Ccmp
        | Kind::Adc => Family::Alu,
        Kind::Ubfm
        | Kind::Sbfm
        | Kind::Bfm
        | Kind::Extr
        | Kind::Lslv
        | Kind::Lsrv
        | Kind::Asrv
        | Kind::Rorv
        | Kind::Madd
        | Kind::Maddl
        | Kind::Umulh
        | Kind::Smulh
        | Kind::Udiv
        | Kind::Sdiv
        | Kind::Rev1 => Family::Bits,
        Kind::Ldr8I
        | Kind::Ldr16I
        | Kind::Ldr32I
        | Kind::Ldr64I
        | Kind::Ldr8W
        | Kind::Ldr16W
        | Kind::Ldr32W
        | Kind::Ldr64W
        | Kind::Ldr8R
        | Kind::Ldr16R
        | Kind::Ldr32R
        | Kind::Ldr64R
        | Kind::Str8I
        | Kind::Str16I
        | Kind::Str32I
        | Kind::Str64I
        | Kind::Str8W
        | Kind::Str16W
        | Kind::Str32W
        | Kind::Str64W
        | Kind::Str8R
        | Kind::Str16R
        | Kind::Str32R
        | Kind::Str64R
        | Kind::Ldp32
        | Kind::Ldp64
        | Kind::Ldp32W
        | Kind::Ldp64W
        | Kind::Stp32
        | Kind::Stp64
        | Kind::Stp32W
        | Kind::Stp64W
        | Kind::LdrV
        | Kind::LdrQI
        | Kind::LdrQW
        | Kind::LdrQR
        | Kind::StrQI
        | Kind::StrQW
        | Kind::StrQR
        | Kind::LdpQ
        | Kind::LdpQW
        | Kind::StpQ
        | Kind::StpQW => Family::Mem,
        Kind::BcondX
        | Kind::CbzX
        | Kind::TbzX
        | Kind::BF
        | Kind::BlF
        | Kind::Bcond
        | Kind::Cbz
        | Kind::Tbz
        | Kind::B
        | Kind::Bl
        | Kind::Br
        | Kind::Blr
        | Kind::Goto => Family::Branch,
        Kind::Generic => Family::Generic,
    }
}

#[must_use]
pub fn supported(g: &Generics, op: &Op) -> bool {
    match family(op.kind) {
        Family::Alu => alu::supported(op),
        Family::Bits => bits::supported(op),
        Family::Mem => mem::supported(op),
        Family::Branch => branch::supported(op),
        Family::Generic => g.table_ok || !matches!(generic_form(op.aux(), op.imm, g.simd), GenericForm::Call),
    }
}

#[must_use]
pub fn usage(g: &Generics, op: &Op) -> Use {
    match family(op.kind) {
        Family::Alu => alu::usage(op),
        Family::Bits => bits::usage(op),
        Family::Mem => mem::usage(op),
        Family::Branch => branch::usage(op),
        Family::Generic => match generic_form(op.aux(), op.imm, g.simd) {
            GenericForm::Call => Use::default(),
            GenericForm::ZeroLoad(load) => mem::usage(&load),
            GenericForm::Fast(fast) => generic_fast::usage(&fast),
            GenericForm::Atomic(form) => atomic::usage(&form),
            GenericForm::Vector(form) => vec::usage(&form),
        },
    }
}

#[derive(Clone, Copy)]
enum Inline {
    ZeroLoad(Op),
    Fast(generic_fast::Fast),
    Atomic(atomic::A),
    Vector(vec::kind::V),
}

fn inline_form(g: &Generics, op: &Op) -> Option<Inline> {
    match generic_form(op.aux(), op.imm, g.simd) {
        GenericForm::Call => None,
        GenericForm::ZeroLoad(load) => Some(Inline::ZeroLoad(load)),
        GenericForm::Fast(fast) => Some(Inline::Fast(fast)),
        GenericForm::Atomic(form) => atomic::enabled(g.isa, &form).then_some(Inline::Atomic(form)),
        GenericForm::Vector(form) => vec::enabled(g.simd, g.isa, &form).then_some(Inline::Vector(form)),
    }
}

#[must_use]
pub fn calls_out(g: &Generics, op: &Op) -> bool {
    match family(op.kind) {
        Family::Branch => true,
        Family::Generic => inline_form(g, op).is_none(),
        Family::Alu | Family::Bits | Family::Mem => false,
    }
}

pub fn emit_op(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    let family = family(op.kind);
    let inline = if family == Family::Generic { inline_form(&e.generics, op) } else { None };
    let consumed = match inline {
        Some(Inline::Vector(v)) => vec::consumes(e, &v),
        _ => false,
    };
    if !consumed {
        vec::flush(e);
    }
    if e.x.stale && (family != Family::Generic || inline.is_some()) {
        reload(e);
        e.x.stale = false;
    }
    match family {
        Family::Alu => alu::emit(e, op, at),
        Family::Bits => bits::emit(e, op, at),
        Family::Mem => mem::emit(e, op, at),
        Family::Branch => branch::emit(e, op, at),
        Family::Generic => emit_generic(e, op, at, inline),
    }
}

fn emit_generic(e: &mut Emit<'_>, op: &Op, at: &At<'_>, inline: Option<Inline>) {
    match inline {
        Some(Inline::ZeroLoad(load)) => mem::emit(e, &load, at),
        Some(Inline::Fast(fast)) => generic_fast::emit(e, &fast, at),
        Some(Inline::Atomic(a)) => atomic::emit(e, &a, at),
        Some(Inline::Vector(v)) => vec::emit(e, &v, at),
        None if e.table => generic_call(e, op, at),
        None => e.hand_back(at.k, at.pc),
    }
}

fn generic_call(e: &mut Emit<'_>, op: &Op, at: &At<'_>) {
    let used = e.usage;
    if !e.x.stale {
        spill(e, &used);
    }
    e.get(L_X);
    e.get(L_CPU);
    e.k64(u64::from(op.aux()));
    Placement::pc(e, at.pc);
    e.call_table(e.generics.address);
    e.set(L_T);
    e.x.stale = true;
    flags::exact_now(e);
    e.get(L_T);
    e.op(I64_EQZ);
    e.op(I32_EQZ);
    e.open(IF, VOID_T);
    e.get(L_T);
    e.k64(HAND_BACK_RESULT);
    e.op(I64_EQ);
    e.open(IF, VOID_T);
    e.hand_back(at.k, at.pc);
    e.close();
    if e.rg.is_some() {
        e.region_side(at.pc.wrapping_add(INSTRUCTION_BYTES), at.k, at.b);
    } else {
        e.exit(at.pc.wrapping_add(INSTRUCTION_BYTES), CODE_SIDE + at.k as u64);
        e.br_exit();
    }
    e.close();
}

fn spill(e: &mut Emit<'_>, used: &Use) {
    flags::sync(e);
    epilogue(e, used);
}

fn reload(e: &mut Emit<'_>) {
    let used = e.usage;
    prologue(e, &used, Kills::NONE);
}

#[must_use]
pub const fn next_pc(op: &Op, pc: u64) -> u64 {
    match op.kind {
        Kind::BF | Kind::BlF => op.imm,
        _ => pc.wrapping_add(INSTRUCTION_BYTES),
    }
}

pub fn begin_member(e: &mut Emit<'_>, ops: &[Op]) {
    e.x.stale = false;
    vec::begin_member(e);
    e.x.alu = Flags::scan(ops);
    e.x.spans.plan(&e.generics, ops);
}

pub fn begin_checked_entry(e: &mut Emit<'_>) {
    e.x.stale = false;
    vec::begin_member(e);
    flags::exact_now(e);
}

pub fn sync(e: &mut Emit<'_>) {
    vec::sync(e);
    if e.x.stale {
        reload(e);
    }
    flags::sync(e);
}

pub fn sync_head(e: &mut Emit<'_>) {
    vec::sync(e);
    if e.x.stale {
        reload(e);
    }
    flags::sync_head(e);
}
