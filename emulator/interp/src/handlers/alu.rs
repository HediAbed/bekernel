#![expect(clippy::inline_always, clippy::many_single_char_names)]

use kwemu_state::arith::{self, add_flags, logic_flags, op2};

use crate::fields::{
    CARRY_SHIFT, FIELD_A, FIELD_B, FIELD_C, FIELD_D, FIELD_E, FIELD_F, FIELD_G, FLAG_SHIFT,
    HALF_IMMEDIATE_SHIFT, HALF_WORD_MASK, NIBBLE_MASK, WIDE_FORM_SHIFT, all, amount, amount_of, byte, count,
    general, mask_taken, narrow_shift, ones_from, set_general,
};
use crate::guest::Guest;
use crate::pass::{Cx, Next};

const CSEL_INCREMENT_SHIFT: u32 = 16;
const CSEL_INVERT_SHIFT: u32 = 17;
const CSEL_NARROW_SHIFT: u32 = 18;
const CCMP_DEFAULT_SHIFT: u32 = 16;
const CCMP_SUBTRACT_SHIFT: u32 = 20;
const CCMP_OPERAND_SHIFT: u32 = 24;
const ADC_SUBTRACT: u64 = 1;
const ADC_SET_FLAGS: u64 = 2;
const ADC_WRITE_SHIFT: u32 = 2;
const ADDSUB_WRITE_SHIFT: u32 = 1;
const LOGIC_INVERT_SHIFT: u32 = 2;
const LOGIC_XOR_SHIFT: u32 = 1;
const REV_RBIT: u64 = 0;
const REV_16: u64 = 1;
const REV_32: u64 = 2;
const REV_64: u64 = 3;
const REV_CLZ: u64 = 4;

#[inline(always)]
const fn bit(value: u64, position: u32) -> u64 {
    (value >> position) & 1
}

#[inline(always)]
pub fn nop<G: Guest>(_cx: &mut Cx<'_, G>, _w: u64, _imm: u64) -> Next {
    Next::Cont
}

#[inline(always)]
pub fn movi<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    set_general(cx.regs.slots(), w, FIELD_A, imm);
    Next::Cont
}

#[inline(always)]
pub fn movk<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let s = cx.regs.slots();
    let half = (w >> HALF_IMMEDIATE_SHIFT) & HALF_WORD_MASK;
    let value = (general(s, w, FIELD_A) & imm) | half.wrapping_shl(count(w, FIELD_D));
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(always)]
pub fn mov<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let s = cx.regs.slots();
    let value = general(s, w, FIELD_B) & imm;
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(always)]
pub fn add_i<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let s = cx.regs.slots();
    let value = general(s, w, FIELD_B).wrapping_add(imm) & ones_from(count(w, FIELD_D));
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(always)]
pub fn adds_i<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let cw = count(w, FIELD_D);
    let s = cx.regs.slots();
    let r = add_flags(general(s, w, FIELD_B).wrapping_shl(cw), imm, byte(w, FIELD_E));
    set_general(s, w, FIELD_A, r.result.wrapping_shr(cw) & all(byte(w, FIELD_F)));
    cx.regs.nzcv = r.nzcv;
    Next::Cont
}

#[inline(always)]
pub fn logic_i<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let s = cx.regs.slots();
    let a = general(s, w, FIELD_B);
    let e = byte(w, FIELD_E);
    let value =
        (((a & imm) & all(e & 1)) | ((a ^ imm) & all(e >> LOGIC_XOR_SHIFT))) & ones_from(count(w, FIELD_D));
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(always)]
pub fn ands_i<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let s = cx.regs.slots();
    let r = general(s, w, FIELD_B) & imm;
    set_general(s, w, FIELD_A, r & all(byte(w, FIELD_F)));
    cx.regs.nzcv = logic_flags(r.wrapping_shl(count(w, FIELD_D)));
    Next::Cont
}

#[inline(always)]
pub fn addsub_r<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let s = cx.regs.slots();
    let g = byte(w, FIELD_G);
    let b = op2(general(s, w, FIELD_C), count(w, FIELD_D), count(w, FIELD_E), imm) ^ all(g & 1);
    let value = general(s, w, FIELD_B).wrapping_add(b).wrapping_add(g & 1) & ones_from(narrow_shift(g));
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(always)]
pub fn addsubs_r<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let s = cx.regs.slots();
    let g = byte(w, FIELD_G);
    let cw = narrow_shift(g);
    let b =
        op2(general(s, w, FIELD_C), count(w, FIELD_D), count(w, FIELD_E), imm).wrapping_shl(cw) ^ all(g & 1);
    let r = add_flags(general(s, w, FIELD_B).wrapping_shl(cw), b, g & 1);
    set_general(s, w, FIELD_A, r.result.wrapping_shr(cw) & all(bit(g, ADDSUB_WRITE_SHIFT)));
    cx.regs.nzcv = r.nzcv;
    Next::Cont
}

#[inline(always)]
pub fn add_rr<G: Guest>(cx: &mut Cx<'_, G>, w: u64, _imm: u64) -> Next {
    let s = cx.regs.slots();
    let g = byte(w, FIELD_G);
    let b = general(s, w, FIELD_C) ^ all(g & 1);
    let value = general(s, w, FIELD_B).wrapping_add(b).wrapping_add(g & 1) & ones_from(narrow_shift(g));
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(always)]
pub fn adds_rr<G: Guest>(cx: &mut Cx<'_, G>, w: u64, _imm: u64) -> Next {
    let s = cx.regs.slots();
    let g = byte(w, FIELD_G);
    let cw = narrow_shift(g);
    let r = add_flags(
        general(s, w, FIELD_B).wrapping_shl(cw),
        general(s, w, FIELD_C).wrapping_shl(cw) ^ all(g & 1),
        g & 1,
    );
    set_general(s, w, FIELD_A, r.result.wrapping_shr(cw) & all(bit(g, ADDSUB_WRITE_SHIFT)));
    cx.regs.nzcv = r.nzcv;
    Next::Cont
}

#[inline(always)]
const fn logic_select(a: u64, b: u64, g: u64) -> u64 {
    ((a & b) & all(g & 1)) | ((a ^ b) & all(bit(g, LOGIC_XOR_SHIFT)))
}

#[inline(always)]
pub fn logic_r<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let s = cx.regs.slots();
    let g = byte(w, FIELD_G);
    let b = op2(general(s, w, FIELD_C), count(w, FIELD_D), count(w, FIELD_E), imm)
        ^ all(bit(g, LOGIC_INVERT_SHIFT));
    let value = logic_select(general(s, w, FIELD_B), b, g) & ones_from(narrow_shift(g));
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(always)]
pub fn logic_ror<G: Guest>(cx: &mut Cx<'_, G>, w: u64, _imm: u64) -> Next {
    let s = cx.regs.slots();
    let g = byte(w, FIELD_G);
    let cw = narrow_shift(g);
    let m = ones_from(cw);
    let v = general(s, w, FIELD_C);
    let b = ((v & m) | (v.wrapping_shl(cw) & !m)).rotate_right(count(w, FIELD_D))
        ^ all(bit(g, LOGIC_INVERT_SHIFT));
    set_general(s, w, FIELD_A, logic_select(general(s, w, FIELD_B), b, g) & m);
    Next::Cont
}

#[inline(always)]
pub fn ands_r<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let s = cx.regs.slots();
    let g = byte(w, FIELD_G);
    let cw = narrow_shift(g);
    let b = op2(general(s, w, FIELD_C), count(w, FIELD_D), count(w, FIELD_E), imm)
        ^ all(bit(g, LOGIC_INVERT_SHIFT));
    let r = (general(s, w, FIELD_B) & b).wrapping_shl(cw);
    set_general(s, w, FIELD_A, r.wrapping_shr(cw) & all(bit(g, LOGIC_XOR_SHIFT)));
    cx.regs.nzcv = logic_flags(r);
    Next::Cont
}

#[inline(always)]
pub fn csel<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let nzcv = cx.regs.nzcv;
    let s = cx.regs.slots();
    let value = if mask_taken(imm, nzcv) {
        general(s, w, FIELD_B)
    } else {
        (general(s, w, FIELD_C) ^ all(bit(imm, CSEL_INVERT_SHIFT)))
            .wrapping_add(bit(imm, CSEL_INCREMENT_SHIFT))
    };
    let narrow = bit(imm, CSEL_NARROW_SHIFT) << WIDE_FORM_SHIFT;
    set_general(s, w, FIELD_A, value & ones_from(amount_of(narrow)));
    Next::Cont
}

#[inline(always)]
pub fn ccmp<G: Guest>(cx: &mut Cx<'_, G>, w: u64, imm: u64) -> Next {
    let cw = count(w, FIELD_D);
    let subtract = bit(imm, CCMP_SUBTRACT_SHIFT);
    let nzcv = cx.regs.nzcv;
    let s = cx.regs.slots();
    let b = general(s, w, FIELD_C).wrapping_add(imm >> CCMP_OPERAND_SHIFT).wrapping_shl(cw) ^ all(subtract);
    let flags = add_flags(general(s, w, FIELD_B).wrapping_shl(cw), b, subtract).nzcv;
    let default = amount_of((imm >> CCMP_DEFAULT_SHIFT) & NIBBLE_MASK) << FLAG_SHIFT;
    cx.regs.nzcv = if mask_taken(imm, nzcv) { flags } else { default };
    Next::Cont
}

#[inline(always)]
pub fn madd<G: Guest>(cx: &mut Cx<'_, G>, w: u64, _imm: u64) -> Next {
    let s = cx.regs.slots();
    let subtract = byte(w, FIELD_E);
    let product = general(s, w, FIELD_B).wrapping_mul(general(s, w, FIELD_C)) ^ all(subtract);
    let value =
        general(s, w, FIELD_D).wrapping_add(product).wrapping_add(subtract) & ones_from(count(w, FIELD_F));
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(always)]
pub fn maddl<G: Guest>(cx: &mut Cx<'_, G>, w: u64, _imm: u64) -> Next {
    let s = cx.regs.slots();
    let value = arith::maddl(
        general(s, w, FIELD_D),
        general(s, w, FIELD_B),
        general(s, w, FIELD_C),
        byte(w, FIELD_E) != 0,
        byte(w, FIELD_F) != 0,
    );
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(always)]
pub fn umulh<G: Guest>(cx: &mut Cx<'_, G>, w: u64, _imm: u64) -> Next {
    let s = cx.regs.slots();
    let value = arith::umulh(general(s, w, FIELD_B), general(s, w, FIELD_C));
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(always)]
pub fn smulh<G: Guest>(cx: &mut Cx<'_, G>, w: u64, _imm: u64) -> Next {
    let s = cx.regs.slots();
    let value = arith::smulh(general(s, w, FIELD_B), general(s, w, FIELD_C));
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(always)]
pub fn udiv<G: Guest>(cx: &mut Cx<'_, G>, w: u64, _imm: u64) -> Next {
    let s = cx.regs.slots();
    let m = ones_from(count(w, FIELD_D));
    let divisor = general(s, w, FIELD_C) & m;
    let value = (general(s, w, FIELD_B) & m).checked_div(divisor).unwrap_or(0);
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(always)]
pub fn sdiv<G: Guest>(cx: &mut Cx<'_, G>, w: u64, _imm: u64) -> Next {
    let s = cx.regs.slots();
    let wide = amount(w, FIELD_D) == 0;
    let value = arith::sdiv(wide, general(s, w, FIELD_B), general(s, w, FIELD_C));
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(never)]
pub fn rev1<G: Guest>(cx: &mut Cx<'_, G>, w: u64, _imm: u64) -> Next {
    let s = cx.regs.slots();
    let wide = byte(w, FIELD_E) == 0;
    let a = general(s, w, FIELD_B);
    let value = match byte(w, FIELD_D) {
        REV_RBIT => arith::rbit(wide, a),
        REV_16 => arith::rev16(wide, a) & ones_from(count(w, FIELD_E)),
        REV_32 => arith::rev32(wide, a),
        REV_64 => arith::rev64(a),
        REV_CLZ => arith::clz(wide, a),
        _ => arith::cls(wide, a),
    };
    set_general(s, w, FIELD_A, value);
    Next::Cont
}

#[inline(always)]
pub fn adc<G: Guest>(cx: &mut Cx<'_, G>, w: u64, _imm: u64) -> Next {
    let g = byte(w, FIELD_G);
    let cw = narrow_shift(g);
    let nzcv = cx.regs.nzcv;
    let carry_in = u64::from((nzcv >> CARRY_SHIFT) & 1);
    let s = cx.regs.slots();
    let r = add_flags(
        general(s, w, FIELD_B).wrapping_shl(cw),
        (general(s, w, FIELD_C) ^ all(g & ADC_SUBTRACT)).wrapping_shl(cw),
        carry_in.wrapping_shl(cw),
    );
    set_general(s, w, FIELD_A, r.result.wrapping_shr(cw) & all(bit(g, ADC_WRITE_SHIFT)));
    if g & ADC_SET_FLAGS != 0 {
        cx.regs.nzcv = r.nzcv;
    }
    Next::Cont
}
