use kwemu_state::layout::production::aes_tab::offset::{IM, IS, MC, S, TD, TE};
use kwemu_state::layout::production::cpu::offset::PRIV;
use kwemu_state::layout::production::cpu_private::offset::JIT;
use kwemu_state::layout::production::jit_state::offset::AES;

use super::emit_util::{I32_ADD, I32_LOAD8_U, L_AES, LQ, LW, get, k128};
use super::kind::{Kind, LANE_BYTES, V};
use crate::emit::Emit;
use crate::locals::L_CPU;
use crate::simd::{I8X16_EXTRACT_LANE_U, I8X16_REPLACE_LANE, I32X4_REPLACE_LANE, I32X4_SPLAT, V128_XOR};
use crate::slots;
use crate::wasm::{I32_LOAD, I32_ROTL, I32_SHL, I32_WRAP, I32_XOR, I64_ADD, I64_EXT_U};

pub const NO_PEND: u8 = 0xff;
const AES_OFF: u64 = (PRIV + JIT + AES) as u64;
const TAB_TE: u64 = TE as u64;
const TAB_TD: u64 = TD as u64;
const TAB_IM: u64 = IM as u64;
const TAB_MC: u64 = MC as u64;
const TAB_S: u64 = S as u64;
const TAB_IS: u64 = IS as u64;
const ENTRY_SHIFT_WORD: u8 = 2;
const ENTRY_SHIFT_BYTE: u8 = 0;
const WORD_ALIGNMENT: u8 = 2;
const BYTE_ALIGNMENT: u8 = 0;
const ROW_BITS: u32 = 8;
const COLUMNS: u8 = 4;
const BYTES: u8 = 16;
const FORWARD: u8 = 1;
const INVERSE: u8 = 3;
const IDENTITY_ROTATION: u8 = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ext {
    pub pend: u8,
    pub dec: bool,
}

impl Ext {
    #[must_use]
    pub const fn new() -> Self {
        Self { pend: NO_PEND, dec: false }
    }
}

impl Default for Ext {
    fn default() -> Self {
        Self::new()
    }
}

const fn row_shift(direction: u8) -> [u8; LANE_BYTES] {
    let mut map = [0; LANE_BYTES];
    let mut i: u8 = 0;
    while i < BYTES {
        map[i as usize] = i % COLUMNS + COLUMNS * ((i / COLUMNS + direction * (i % COLUMNS)) % COLUMNS);
        i += 1;
    }
    map
}

const SHIFT_ROWS: [u8; LANE_BYTES] = row_shift(FORWARD);
const INV_SHIFT_ROWS: [u8; LANE_BYTES] = row_shift(INVERSE);
const IDENTITY: [u8; LANE_BYTES] = row_shift(IDENTITY_ROTATION);

pub fn begin_member(e: &mut Emit<'_>) {
    e.x.vec = Ext::new();
}

#[must_use]
pub fn consumes(e: &Emit<'_>, v: &V) -> bool {
    (v.k == Kind::Aesmc || v.k == Kind::Aesimc)
        && e.x.vec.pend == v.n
        && v.d == v.n
        && e.x.vec.dec == (v.k == Kind::Aesimc)
}

fn table_address(e: &mut Emit<'_>, local: u32, byte: u8, shift: u8) {
    e.get(local);
    e.vlane(I8X16_EXTRACT_LANE_U, byte);
    if shift != 0 {
        e.k32(i32::from(shift));
        e.op(I32_SHL);
    }
    if e.mem32 {
        e.get(L_CPU);
        e.op(I32_WRAP);
        e.op(I32_ADD);
    } else {
        e.op(I64_EXT_U);
        e.get(L_CPU);
        e.op(I64_ADD);
    }
}

pub fn sync(e: &mut Emit<'_>) {
    let pending = e.x.vec.pend;
    if pending == NO_PEND {
        return;
    }
    let inverse = e.x.vec.dec;
    let perm = if inverse { INV_SHIFT_ROWS } else { SHIFT_ROWS };
    k128(e, 0, 0);
    let mut i: u8 = 0;
    while i < BYTES {
        table_address(e, L_AES, perm[usize::from(i)], ENTRY_SHIFT_BYTE);
        e.mem(I32_LOAD8_U, BYTE_ALIGNMENT, AES_OFF + if inverse { TAB_IS } else { TAB_S });
        e.vlane(I8X16_REPLACE_LANE, i);
        i = i.wrapping_add(1);
    }
    slots::set_v(e, pending);
}

pub fn flush(e: &mut Emit<'_>) {
    sync(e);
    e.x.vec.pend = NO_PEND;
}

fn columns(e: &mut Emit<'_>, local: u32, table: u64, perm: &[u8; LANE_BYTES]) {
    let mut column: u8 = 0;
    while column < COLUMNS {
        let mut row: u8 = 0;
        while row < COLUMNS {
            table_address(e, local, perm[usize::from(COLUMNS * column + row)], ENTRY_SHIFT_WORD);
            e.mem(I32_LOAD, WORD_ALIGNMENT, AES_OFF + table);
            if row > 0 {
                e.k32(i32::from(row) * ROW_BITS.cast_signed());
                e.op(I32_ROTL);
                e.op(I32_XOR);
            }
            row = row.wrapping_add(1);
        }
        e.set(LW + u32::from(column));
        column = column.wrapping_add(1);
    }
    e.get(LW);
    e.vop(I32X4_SPLAT);
    let mut lane: u8 = 1;
    while lane < COLUMNS {
        e.get(LW + u32::from(lane));
        e.vlane(I32X4_REPLACE_LANE, lane);
        lane = lane.wrapping_add(1);
    }
}

pub fn round_key(e: &mut Emit<'_>, v: &V) {
    get(e, v.d);
    get(e, v.n);
    e.vop(V128_XOR);
    e.set(L_AES);
    e.x.vec.pend = v.d;
    e.x.vec.dec = v.k == Kind::Aesd;
}

pub fn mix(e: &mut Emit<'_>, v: &V) {
    let inverse = v.k == Kind::Aesimc;
    if consumes(e, v) {
        e.x.vec.pend = NO_PEND;
        let (table, perm) = if inverse { (TAB_TD, &INV_SHIFT_ROWS) } else { (TAB_TE, &SHIFT_ROWS) };
        columns(e, L_AES, table, perm);
    } else {
        get(e, v.n);
        e.set(LQ);
        columns(e, LQ, if inverse { TAB_IM } else { TAB_MC }, &IDENTITY);
    }
    slots::set_v(e, v.d);
}
