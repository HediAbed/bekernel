use crate::dispatch::Generics;
use crate::emit::{BUF_SIZE, Emit};
use crate::facts::{UnitFacts, unit_facts};
use crate::member::{MemberRef, emit_body, start};
use crate::placement::Placement;
use crate::region::Member;
use crate::wasm::I64_T;

pub const CAP_AVAILABLE: u32 = 1;
pub const CAP_MEM32: u32 = 2;
pub const CAP_EAGER: u32 = 4;
pub const CAP_SHARED: u32 = 8;
pub const CAP_TABLE: u32 = 16;
pub const CAP_SIMD: u32 = 32;
pub const CAP_TAIL: u32 = 128;

const MAGIC_AND_VERSION: [u8; 8] = [0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
const TYPE_SECTION: [u8; 11] = [0x01, 0x10, 0x02, 0x60, 0x04, I64_T, I64_T, I64_T, I64_T, 0x01, I64_T];
const HELPER_TYPE: [u8; 7] = [0x60, 0x03, I64_T, I64_T, I64_T, 0x01, I64_T];
const IMPORT_SECTION: u8 = 0x02;
const IMPORT_MODULE: [u8; 4] = [0x03, b'e', b'n', b'v'];
const MEMORY_IMPORT_NAME: [u8; 8] = [0x06, b'm', b'e', b'm', b'o', b'r', b'y', 0x02];
const TABLE_IMPORT_NAME: [u8; 8] = [0x05, b't', b'a', b'b', b'l', b'e', 0x01, 0x70];
const TABLE_ENTRY_BYTES: u8 = 14;
const PLAIN_MEMORY_BYTES: u8 = 0x0f;
const SHARED_MEMORY_BYTES: u8 = 0x12;
const WITH_TABLE_IMPORTS: u8 = 2;
const WITHOUT_TABLE_IMPORTS: u8 = 1;
const MEMORY32_FLAGS: u8 = 0x00;
const MEMORY64_FLAGS: u8 = 0x04;
const SHARED_MEMORY32_FLAGS: u8 = 0x03;
const SHARED_MEMORY64_FLAGS: u8 = 0x07;
const SHARED_MINIMUM_FIRST: u8 = 0x00;
const SHARED_MAXIMUM_PADDING: [u8; 2] = [0x80, 0x80];
const SHARED_MAXIMUM_32: u8 = 0x04;
const SHARED_MAXIMUM_64: u8 = 0x10;
const NO_MINIMUM: u8 = 0x00;
const FUNCTION_SECTION: [u8; 4] = [0x03, 0x02, 0x01, 0x00];
const EXPORT_SECTION: [u8; 7] = [0x07, 0x05, 0x01, 0x01, b'f', 0x00, 0x00];
const CODE_SECTION: u8 = 0x0a;
const FUNCTION_COUNT: u64 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleError {
    Unsupported,
    Overflow,
    NoRawWords,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Absolute,
    Shareable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Emitted {
    pub length: usize,
    pub facts: UnitFacts,
    pub checks: u32,
    pub shared: u32,
    pub direct_hops: u32,
    pub dispatched_hops: u32,
}

#[must_use]
pub const fn chaining(caps: u32) -> bool {
    caps & CAP_AVAILABLE != 0 && caps & CAP_TABLE != 0 && caps & CAP_TAIL != 0
}

fn has_raw_words(members: &[Member<'_>]) -> bool {
    members.iter().all(|member| member.raw.count() == usize::from(member.block.ninsn))
}

fn header(e: &mut Emit<'_>) {
    e.ops(&MAGIC_AND_VERSION);
    e.ops(&TYPE_SECTION);
    e.ops(&HELPER_TYPE);
    memory_and_table_imports(e);
    e.ops(&FUNCTION_SECTION);
    e.ops(&EXPORT_SECTION);
    e.op(CODE_SECTION);
}

fn memory_and_table_imports(e: &mut Emit<'_>) {
    let memory_bytes = if e.shared { SHARED_MEMORY_BYTES } else { PLAIN_MEMORY_BYTES };
    let table_bytes = if e.table { TABLE_ENTRY_BYTES } else { 0 };
    let imports = if e.table { WITH_TABLE_IMPORTS } else { WITHOUT_TABLE_IMPORTS };
    e.ops(&[IMPORT_SECTION, memory_bytes + table_bytes, imports]);
    e.ops(&IMPORT_MODULE);
    e.ops(&MEMORY_IMPORT_NAME);
    if e.shared {
        let flags = if e.mem32 { SHARED_MEMORY32_FLAGS } else { SHARED_MEMORY64_FLAGS };
        let maximum = if e.mem32 { SHARED_MAXIMUM_32 } else { SHARED_MAXIMUM_64 };
        e.op(flags);
        e.op(SHARED_MINIMUM_FIRST);
        e.ops(&SHARED_MAXIMUM_PADDING);
        e.op(maximum);
    } else {
        e.op(if e.mem32 { MEMORY32_FLAGS } else { MEMORY64_FLAGS });
        e.op(NO_MINIMUM);
    }
    if e.table {
        e.ops(&IMPORT_MODULE);
        e.ops(&TABLE_IMPORT_NAME);
        e.op(if e.mem32 { MEMORY32_FLAGS } else { MEMORY64_FLAGS });
        e.op(NO_MINIMUM);
    }
}

pub fn emit_module<'a>(
    buf: &'a mut [u8; BUF_SIZE],
    caps: u32,
    generics: Generics,
    members: &'a [Member<'a>],
    form: Form,
    limit: &mut usize,
) -> Result<Emitted, ModuleError> {
    if form == Form::Shareable && !has_raw_words(members) {
        return Err(ModuleError::NoRawWords);
    }
    let prefix = start(&generics, members, limit).map_err(|_| ModuleError::Unsupported)?;
    let mut e = Emit::new(buf, caps & CAP_MEM32 != 0);
    if let (Form::Shareable, Some(first)) = (form, members.first()) {
        e.placement = Placement::page_relative(first.block.pc);
        e.member_ref = MemberRef::Table;
    }
    e.shared = caps & CAP_SHARED != 0;
    e.table = caps & CAP_TABLE != 0;
    e.simd = caps & CAP_SIMD != 0;
    e.chain = form == Form::Absolute && chaining(caps);
    e.generics = generics;
    header(&mut e);
    let code_section = e.reserve();
    e.uleb(FUNCTION_COUNT);
    let body = e.reserve();
    emit_body(&mut e, members, prefix).map_err(|_| ModuleError::Unsupported)?;
    e.patch(body);
    e.patch(code_section);
    if e.ok {
        Ok(Emitted {
            length: e.pos,
            facts: unit_facts(caps, members),
            checks: e.x.checks,
            shared: e.x.shared,
            direct_hops: e.x.direct_hops,
            dispatched_hops: e.x.dispatched_hops,
        })
    } else {
        Err(ModuleError::Overflow)
    }
}
