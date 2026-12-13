use kwemu_decode::{Kind, Op};
use kwemu_state::flags::{C, N, NZCV_SHIFT, Z, condition_holds};

use crate::dispatch::{Family, family};
use crate::emit::Emit;
use crate::locals::{L_ALU, L_NZCV};
use crate::wasm::{
    I32_AND, I32_OR, I32_WRAP, I64_AND, I64_EQ, I64_EQZ, I64_EXT_U, I64_GE_S, I64_GE_U, I64_GT_S, I64_GT_U,
    I64_LE_S, I64_LE_U, I64_LT_S, I64_LT_U, I64_NE, I64_OR, I64_SHL, I64_SHR_U, I64_XOR, SELECT,
};

pub const L_FA: u32 = L_ALU;
pub const L_FB: u32 = L_ALU + 1;
pub const L_FR: u32 = L_ALU + 2;
pub const L_FC: u32 = L_ALU + 3;

const TRACKED_OPS: usize = 64;
const CONDITION_VALUES: u32 = 16;
const CONDITION_COUNT: usize = CONDITION_VALUES as usize;
const ADCS_WRITES: u8 = 4;
const ADC_SETS_FLAGS: u8 = 2;
pub const WORD_SHIFT: u64 = 32;
pub const Z_POSITION: u64 = Z.trailing_zeros() as u64;
pub const C_POSITION: u64 = C.trailing_zeros() as u64;
pub const SIGN_POSITION: u64 = 63;
pub const NZCV_POSITION: u64 = NZCV_SHIFT as u64;
pub const N_MASK: u64 = N as u64;
const CARRY_IN_CONDITION: usize = 2;
pub const ALWAYS_MASK: u16 = u16::MAX;
const FAMILY_EQ: u8 = 0;
const FAMILY_CS: u8 = 1;
const FAMILY_MI: u8 = 2;
const FAMILY_VS: u8 = 3;
const FAMILY_HI: u8 = 4;
const FAMILY_GE: u8 = 5;
const FAMILY_GT: u8 = 6;
const COND_EQ: u8 = 0;
const COND_NE: u8 = 1;
const COND_CS: u8 = 2;
const COND_CC: u8 = 3;
const COND_HI: u8 = 8;
const COND_LS: u8 = 9;
const COND_GE: u8 = 10;
const COND_LT: u8 = 11;
const COND_GT: u8 = 12;
const FAMILY_SHIFT: u8 = 1;

const fn condition_mask(condition: u32) -> u16 {
    let mut mask = 0_u16;
    let mut nzcv = 0_u32;
    while nzcv < CONDITION_VALUES {
        if condition_holds(nzcv << NZCV_SHIFT, condition) {
            mask |= 1_u16 << nzcv;
        }
        nzcv += 1;
    }
    mask
}

const fn condition_masks() -> [u16; CONDITION_COUNT] {
    let mut table = [0_u16; CONDITION_COUNT];
    let mut condition = 0_u32;
    while condition < CONDITION_VALUES {
        table[condition as usize] = condition_mask(condition);
        condition += 1;
    }
    table
}

pub const CONDITION_MASKS: [u16; CONDITION_COUNT] = condition_masks();
const CARRY_IN_MASK: u16 = CONDITION_MASKS[CARRY_IN_CONDITION];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FlagKind {
    Exact,
    Add,
    Sub,
    Logic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flags {
    pub kind: FlagKind,
    pub bk: Option<u64>,
    pub ccmp: bool,
    pub def: u8,
    pub synced: bool,
    pub dead: u64,
    pub last: u64,
    pub head_dead: bool,
}

impl Flags {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            kind: FlagKind::Exact,
            bk: None,
            ccmp: false,
            def: 0,
            synced: true,
            dead: 0,
            last: 0,
            head_dead: false,
        }
    }

    #[must_use]
    pub fn scan(ops: &[Op]) -> Self {
        let mut x = Self::new();
        let mut live = true;
        let mut written = false;
        for (k, op) in ops.iter().enumerate().rev() {
            let fx = effect(op);
            if fx == Fx::None {
                continue;
            }
            if fx == Fx::Use || k >= TRACKED_OPS {
                live = true;
                continue;
            }
            let bit = bit_of(k);
            if !live {
                x.dead |= bit;
            }
            if !written {
                x.last |= bit;
            }
            written = true;
            live = match fx {
                Fx::Write => false,
                Fx::Adcs => live || op.g & ADCS_WRITES != 0,
                Fx::Ccmp | Fx::None | Fx::Use => live,
            };
        }
        x.head_dead = ops.iter().map(effect).find(|fx| *fx != Fx::None) == Some(Fx::Write);
        x
    }

    #[must_use]
    pub fn is_dead(&self, k: usize) -> bool {
        self.dead & bit_of(k) != 0
    }

    fn is_last(&self, k: usize) -> bool {
        self.last & bit_of(k) != 0
    }
}

impl Default for Flags {
    fn default() -> Self {
        Self::new()
    }
}

fn bit_of(k: usize) -> u64 {
    u32::try_from(k).ok().and_then(|shift| 1_u64.checked_shl(shift)).unwrap_or_default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fx {
    None,
    Write,
    Ccmp,
    Adcs,
    Use,
}

fn effect(op: &Op) -> Fx {
    match family(op.kind) {
        Family::Bits => Fx::None,
        Family::Alu => match op.kind {
            Kind::AddsI | Kind::AndsI | Kind::AddsubsR | Kind::AddsRr | Kind::AndsR => Fx::Write,
            Kind::Ccmp => Fx::Ccmp,
            Kind::Adc if op.g & ADC_SETS_FLAGS != 0 => Fx::Adcs,
            Kind::Csel | Kind::Adc => Fx::Use,
            _ => Fx::None,
        },
        Family::Branch => {
            if matches!(op.kind, Kind::BF | Kind::BlF) {
                Fx::None
            } else {
                Fx::Use
            }
        }
        Family::Mem | Family::Generic => Fx::Use,
    }
}

pub fn produced(
    e: &mut Emit<'_>,
    k: usize,
    self_loop: bool,
    kind: FlagKind,
    bk: Option<u64>,
    ccmp: bool,
    def: u8,
) {
    e.x.alu.kind = kind;
    e.x.alu.bk = bk;
    e.x.alu.ccmp = ccmp;
    e.x.alu.def = def;
    e.x.alu.synced = kind == FlagKind::Exact;
    let last = e.x.alu.is_last(k);
    if last && (!self_loop || e.rg.is_some()) && !e.x.alu.synced {
        materialise(e);
        e.set(L_NZCV);
        e.x.alu.synced = true;
    }
}

pub fn exact_now(e: &mut Emit<'_>) {
    e.x.alu.kind = FlagKind::Exact;
    e.x.alu.bk = None;
    e.x.alu.ccmp = false;
    e.x.alu.synced = true;
}

pub fn sync(e: &mut Emit<'_>) {
    if e.x.alu.synced {
        return;
    }
    materialise(e);
    e.set(L_NZCV);
}

pub fn sync_head(e: &mut Emit<'_>) {
    if !e.x.alu.head_dead {
        sync(e);
    }
}

fn condition_of(mask: u16) -> Option<u8> {
    CONDITION_MASKS.iter().position(|candidate| *candidate == mask).and_then(|index| u8::try_from(index).ok())
}

fn push_b(e: &mut Emit<'_>) {
    match e.x.alu.bk {
        Some(k) => e.k64(k),
        None => e.get(L_FB),
    }
}

fn overflow(e: &mut Emit<'_>) {
    if e.x.alu.kind == FlagKind::Sub {
        e.get(L_FA);
        push_b(e);
        e.op(I64_XOR);
        e.get(L_FA);
        e.get(L_FR);
    } else {
        e.get(L_FA);
        e.get(L_FR);
        e.op(I64_XOR);
        push_b(e);
        e.get(L_FR);
    }
    e.op(I64_XOR);
    e.op(I64_AND);
}

fn sign(e: &mut Emit<'_>, set: bool) {
    e.k64(0);
    e.op(if set { I64_LT_S } else { I64_GE_S });
}

fn carry_add(e: &mut Emit<'_>, set: bool) {
    e.get(L_FR);
    e.get(L_FA);
    e.op(if set { I64_LT_U } else { I64_GE_U });
}

fn zero(e: &mut Emit<'_>, ne: bool) {
    e.get(L_FR);
    if ne {
        e.k64(0);
        e.op(I64_NE);
    } else {
        e.op(I64_EQZ);
    }
}

fn combine(e: &mut Emit<'_>, positive: bool) {
    e.op(if positive { I32_AND } else { I32_OR });
}

fn subtract_compare(condition: u8) -> u8 {
    match condition {
        COND_EQ => I64_EQ,
        COND_NE => I64_NE,
        COND_CS => I64_GE_U,
        COND_CC => I64_LT_U,
        COND_HI => I64_GT_U,
        COND_LS => I64_LE_U,
        COND_GE => I64_GE_S,
        COND_LT => I64_LT_S,
        COND_GT => I64_GT_S,
        _ => I64_LE_S,
    }
}

fn inner_subtract(e: &mut Emit<'_>, condition: u8, positive: bool) {
    if condition >> FAMILY_SHIFT == FAMILY_VS {
        overflow(e);
        sign(e, positive);
        return;
    }
    e.get(L_FA);
    push_b(e);
    e.op(subtract_compare(condition));
}

fn inner_add(e: &mut Emit<'_>, condition: u8, positive: bool) {
    match condition >> FAMILY_SHIFT {
        FAMILY_EQ => zero(e, !positive),
        FAMILY_CS => carry_add(e, positive),
        FAMILY_VS => {
            overflow(e);
            sign(e, positive);
        }
        FAMILY_HI => {
            carry_add(e, positive);
            zero(e, positive);
            combine(e, positive);
        }
        _ => {
            e.get(L_FR);
            overflow(e);
            e.op(I64_XOR);
            sign(e, !positive);
            if condition >> FAMILY_SHIFT == FAMILY_GT {
                zero(e, positive);
                combine(e, positive);
            }
        }
    }
}

fn inner_logic(e: &mut Emit<'_>, condition: u8, positive: bool) {
    match condition >> FAMILY_SHIFT {
        FAMILY_EQ => zero(e, !positive),
        FAMILY_CS | FAMILY_VS | FAMILY_HI => e.k32(i32::from(!positive)),
        FAMILY_GE => {
            e.get(L_FR);
            sign(e, !positive);
        }
        _ => {
            e.get(L_FR);
            e.k64(0);
            e.op(if positive { I64_GT_S } else { I64_LE_S });
        }
    }
}

fn inner(e: &mut Emit<'_>, condition: u8) {
    let positive = condition & 1 == 0;
    if condition >> FAMILY_SHIFT == FAMILY_MI {
        e.get(L_FR);
        return sign(e, positive);
    }
    match e.x.alu.kind {
        FlagKind::Exact => {}
        FlagKind::Sub => inner_subtract(e, condition, positive),
        FlagKind::Add => inner_add(e, condition, positive),
        FlagKind::Logic => inner_logic(e, condition, positive),
    }
}

fn test_mask(e: &mut Emit<'_>, mask: u16, exact: bool) {
    e.k64(u64::from(mask));
    if exact {
        e.get(L_NZCV);
    } else {
        nzcv(e);
    }
    e.k64(NZCV_POSITION);
    e.op(I64_SHR_U);
    e.op(I64_SHR_U);
    e.op(I32_WRAP);
    e.k32(1);
    e.op(I32_AND);
}

pub fn cond(e: &mut Emit<'_>, mask: u16) {
    if mask == ALWAYS_MASK {
        return e.k32(1);
    }
    let Some(condition) = condition_of(mask) else {
        return test_mask(e, mask, false);
    };
    if e.x.alu.kind == FlagKind::Exact {
        return test_mask(e, mask, true);
    }
    inner(e, condition);
    if e.x.alu.ccmp {
        e.k32(i32::from(mask.wrapping_shr(u32::from(e.x.alu.def)) & 1 != 0));
        e.get(L_FC);
        e.op(I32_WRAP);
        e.op(SELECT);
    }
}

pub fn carry_in(e: &mut Emit<'_>) {
    cond(e, CARRY_IN_MASK);
}

pub fn nzcv(e: &mut Emit<'_>) {
    if e.x.alu.synced {
        return e.get(L_NZCV);
    }
    materialise(e);
}

fn materialise(e: &mut Emit<'_>) {
    let x = e.x.alu;
    if x.kind == FlagKind::Exact {
        return e.get(L_NZCV);
    }
    e.get(L_FR);
    e.k64(WORD_SHIFT);
    e.op(I64_SHR_U);
    e.k64(N_MASK);
    e.op(I64_AND);
    e.get(L_FR);
    e.op(I64_EQZ);
    e.op(I64_EXT_U);
    e.k64(Z_POSITION);
    e.op(I64_SHL);
    e.op(I64_OR);
    if x.kind != FlagKind::Logic {
        if x.kind == FlagKind::Sub {
            e.get(L_FA);
            push_b(e);
            e.op(I64_GE_U);
        } else {
            carry_add(e, true);
        }
        e.op(I64_EXT_U);
        e.k64(C_POSITION);
        e.op(I64_SHL);
        e.op(I64_OR);
        overflow(e);
        e.k64(SIGN_POSITION);
        e.op(I64_SHR_U);
        e.k64(NZCV_POSITION);
        e.op(I64_SHL);
        e.op(I64_OR);
    }
    if x.ccmp {
        e.k64(u64::from(x.def) << NZCV_POSITION);
        e.get(L_FC);
        e.op(I32_WRAP);
        e.op(SELECT);
    }
}
