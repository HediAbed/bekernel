use kwemu_executor::encode::Regs;
use kwemu_executor::encode::branch::{
    KIND_RET, branch, branch_condition, branch_register, breakpoint, compare_branch, test_branch,
};
use kwemu_executor::encode::integer::{Arith, add_sub_imm, conditional_select, logical_shifted, move_wide};
use kwemu_executor::encode::memory::{
    MODE_POST, MODE_PRE, NO_POST_REGISTER, PAIR_OFFSET_KIND, PAIR_POST, PAIR_PRE, load_store_indexed,
    load_store_pair, load_store_unsigned, structure_multiple,
};
use kwemu_executor::encode::system::{
    NOP, SystemRegister, data_cache_zero, instruction_cache_invalidate, read_system,
};

pub const ZR: u32 = 31;
pub const SP: u32 = 31;
pub const PAGE_WORDS: usize = 1024;

const SIZE_DOUBLE: u32 = 3;
const SIZE_QUAD: u32 = 0;
const OPC_STORE: u32 = 0;
const OPC_LOAD: u32 = 1;
const OPC_STORE_QUAD: u32 = 2;
const OPC_LOAD_QUAD: u32 = 3;
const PAIR_DOUBLE: u32 = 2;
const PAIR_QUAD: u32 = 2;
const DOUBLE_BYTES: i64 = 8;
const QUAD_BYTES: i64 = 16;
const DOUBLE_WORD_BYTES: u32 = 8;
const QUAD_WORD_BYTES: u32 = 16;
const ORR: u32 = 1;
const MOVZ: u32 = 2;
const MOVK: u32 = 3;
const SELECT: (u32, u32) = (0, 0);
const SELECT_INCREMENT: (u32, u32) = (0, 1);
const FLIP_CONDITION: u32 = 1;
const FOUR_REGISTER_STRUCTURE: u32 = 0;
const BYTE_ELEMENTS: u32 = 0;

pub fn st4_post(vt: u32, rn: u32) -> u32 {
    structure_multiple(
        true,
        false,
        (FOUR_REGISTER_STRUCTURE, BYTE_ELEMENTS),
        Some(NO_POST_REGISTER),
        Regs::two(vt, rn),
    )
}

pub fn ld4_post(vt: u32, rn: u32) -> u32 {
    structure_multiple(
        true,
        true,
        (FOUR_REGISTER_STRUCTURE, BYTE_ELEMENTS),
        Some(NO_POST_REGISTER),
        Regs::two(vt, rn),
    )
}

pub fn ldr(rt: u32, rn: u32, offset: u32) -> u32 {
    load_store_unsigned(SIZE_DOUBLE, false, OPC_LOAD, offset / DOUBLE_WORD_BYTES, (rn, rt))
}

pub fn str(rt: u32, rn: u32, offset: u32) -> u32 {
    load_store_unsigned(SIZE_DOUBLE, false, OPC_STORE, offset / DOUBLE_WORD_BYTES, (rn, rt))
}

pub fn ldr_pre(rt: u32, rn: u32, offset: i64) -> u32 {
    load_store_indexed(SIZE_DOUBLE, false, OPC_LOAD, (MODE_PRE, offset), (rn, rt))
}

pub fn ldr_post(rt: u32, rn: u32, offset: i64) -> u32 {
    load_store_indexed(SIZE_DOUBLE, false, OPC_LOAD, (MODE_POST, offset), (rn, rt))
}

pub fn str_pre(rt: u32, rn: u32, offset: i64) -> u32 {
    load_store_indexed(SIZE_DOUBLE, false, OPC_STORE, (MODE_PRE, offset), (rn, rt))
}

pub fn str_post(rt: u32, rn: u32, offset: i64) -> u32 {
    load_store_indexed(SIZE_DOUBLE, false, OPC_STORE, (MODE_POST, offset), (rn, rt))
}

pub fn ldp(rt: u32, rt2: u32, rn: u32, offset: i64) -> u32 {
    load_store_pair(PAIR_DOUBLE, false, PAIR_OFFSET_KIND, true, offset / DOUBLE_BYTES, (rt, rt2, rn))
}

pub fn stp(rt: u32, rt2: u32, rn: u32, offset: i64) -> u32 {
    load_store_pair(PAIR_DOUBLE, false, PAIR_OFFSET_KIND, false, offset / DOUBLE_BYTES, (rt, rt2, rn))
}

pub fn ldp_pre(rt: u32, rt2: u32, rn: u32, offset: i64) -> u32 {
    load_store_pair(PAIR_DOUBLE, false, PAIR_PRE, true, offset / DOUBLE_BYTES, (rt, rt2, rn))
}

pub fn stp_pre(rt: u32, rt2: u32, rn: u32, offset: i64) -> u32 {
    load_store_pair(PAIR_DOUBLE, false, PAIR_PRE, false, offset / DOUBLE_BYTES, (rt, rt2, rn))
}

pub fn ldp_post(rt: u32, rt2: u32, rn: u32, offset: i64) -> u32 {
    load_store_pair(PAIR_DOUBLE, false, PAIR_POST, true, offset / DOUBLE_BYTES, (rt, rt2, rn))
}

pub fn ldq(vt: u32, rn: u32, offset: u32) -> u32 {
    load_store_unsigned(SIZE_QUAD, true, OPC_LOAD_QUAD, offset / QUAD_WORD_BYTES, (rn, vt))
}

pub fn stq(vt: u32, rn: u32, offset: u32) -> u32 {
    load_store_unsigned(SIZE_QUAD, true, OPC_STORE_QUAD, offset / QUAD_WORD_BYTES, (rn, vt))
}

pub fn ldq_post(vt: u32, rn: u32, offset: i64) -> u32 {
    load_store_indexed(SIZE_QUAD, true, OPC_LOAD_QUAD, (MODE_POST, offset), (rn, vt))
}

pub fn stq_pre(vt: u32, rn: u32, offset: i64) -> u32 {
    load_store_indexed(SIZE_QUAD, true, OPC_STORE_QUAD, (MODE_PRE, offset), (rn, vt))
}

pub fn ldp_q(vt: u32, vt2: u32, rn: u32, offset: i64) -> u32 {
    load_store_pair(PAIR_QUAD, true, PAIR_OFFSET_KIND, true, offset / QUAD_BYTES, (vt, vt2, rn))
}

pub fn stp_q(vt: u32, vt2: u32, rn: u32, offset: i64) -> u32 {
    load_store_pair(PAIR_QUAD, true, PAIR_OFFSET_KIND, false, offset / QUAD_BYTES, (vt, vt2, rn))
}

const fn arith(subtract: bool, flags: bool) -> Arith {
    Arith { wide: true, subtract, flags }
}

pub fn add_imm(rd: u32, rn: u32, immediate: u32) -> u32 {
    add_sub_imm(arith(false, false), false, immediate, Regs::two(rd, rn))
}

pub fn sub_imm(rd: u32, rn: u32, immediate: u32) -> u32 {
    add_sub_imm(arith(true, false), false, immediate, Regs::two(rd, rn))
}

pub fn subs_imm(rd: u32, rn: u32, immediate: u32) -> u32 {
    add_sub_imm(arith(true, true), false, immediate, Regs::two(rd, rn))
}

pub fn cmp_imm(wide: bool, rn: u32, immediate: u32) -> u32 {
    add_sub_imm(Arith { wide, subtract: true, flags: true }, false, immediate, Regs::two(ZR, rn))
}

pub fn cmn_imm(wide: bool, rn: u32, immediate: u32) -> u32 {
    add_sub_imm(Arith { wide, subtract: false, flags: true }, false, immediate, Regs::two(ZR, rn))
}

pub fn mov(rd: u32, rm: u32) -> u32 {
    logical_shifted(true, ORR, false, (0, 0), Regs::new(rd, ZR, rm))
}

pub fn movz(rd: u32, immediate: u32) -> u32 {
    move_wide(true, MOVZ, 0, immediate, rd)
}

pub fn movk(rd: u32, immediate: u32, halfword: u32) -> u32 {
    move_wide(true, MOVK, halfword, immediate, rd)
}

pub fn csel(rd: u32, rn: u32, rm: u32, condition: u32) -> u32 {
    conditional_select(true, SELECT, condition, Regs::new(rd, rn, rm))
}

pub fn cset(rd: u32, condition: u32) -> u32 {
    conditional_select(true, SELECT_INCREMENT, condition ^ FLIP_CONDITION, Regs::new(rd, ZR, ZR))
}

pub const LINK_REGISTER: u32 = 30;

pub fn ret() -> u32 {
    branch_register(KIND_RET, LINK_REGISTER)
}

pub fn brk() -> u32 {
    breakpoint(0)
}

pub fn mrs_nzcv(rt: u32) -> u32 {
    read_system(SystemRegister::Nzcv, rt)
}

pub fn mrs_fpcr(rt: u32) -> u32 {
    read_system(SystemRegister::Fpcr, rt)
}

pub fn dc_zva(rt: u32) -> u32 {
    data_cache_zero(rt)
}

pub fn ic_ivau(rt: u32) -> u32 {
    instruction_cache_invalidate(rt)
}

#[derive(Clone, Copy, Debug)]
pub struct Label(usize);

#[derive(Debug)]
pub struct UnboundLabel;

impl std::fmt::Display for UnboundLabel {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "a label was used but never bound")
    }
}

impl std::error::Error for UnboundLabel {}

#[derive(Clone, Copy, Debug)]
enum Jump {
    Always,
    Link,
    Condition(u32),
    CompareZero(u32),
    TestBit { nonzero: bool, bit: u32, rt: u32 },
}

#[derive(Default)]
pub struct Asm {
    words: Vec<u32>,
    bound: Vec<Option<usize>>,
    jumps: Vec<(usize, Jump, Label)>,
}

impl Asm {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn emit(&mut self, words: impl IntoIterator<Item = u32>) -> &mut Self {
        self.words.extend(words);
        self
    }

    pub fn label(&mut self) -> Label {
        self.bound.push(None);
        Label(self.bound.len() - 1)
    }

    pub fn bind(&mut self, label: Label) -> &mut Self {
        self.bound[label.0] = Some(self.words.len());
        self
    }

    pub fn here(&self) -> u32 {
        u32::try_from(self.words.len()).unwrap_or_default()
    }

    pub fn pad_to_page(&mut self, page: usize) -> &mut Self {
        self.words.resize(page * PAGE_WORDS, NOP);
        self
    }

    fn jump(&mut self, kind: Jump, label: Label) -> &mut Self {
        self.jumps.push((self.words.len(), kind, label));
        self.words.push(NOP);
        self
    }

    pub fn b(&mut self, label: Label) -> &mut Self {
        self.jump(Jump::Always, label)
    }

    pub fn bl(&mut self, label: Label) -> &mut Self {
        self.jump(Jump::Link, label)
    }

    pub fn tbz(&mut self, rt: u32, bit: u32, label: Label) -> &mut Self {
        self.jump(Jump::TestBit { nonzero: false, bit, rt }, label)
    }

    pub fn tbnz(&mut self, rt: u32, bit: u32, label: Label) -> &mut Self {
        self.jump(Jump::TestBit { nonzero: true, bit, rt }, label)
    }

    pub fn b_cond(&mut self, condition: u32, label: Label) -> &mut Self {
        self.jump(Jump::Condition(condition), label)
    }

    pub fn cbz(&mut self, rt: u32, label: Label) -> &mut Self {
        self.jump(Jump::CompareZero(rt), label)
    }

    pub fn finish(mut self) -> Result<Vec<u32>, UnboundLabel> {
        for (at, kind, label) in std::mem::take(&mut self.jumps) {
            let target = self.bound[label.0].ok_or(UnboundLabel)?;
            let words = i64::try_from(target).unwrap_or_default() - i64::try_from(at).unwrap_or_default();
            self.words[at] = match kind {
                Jump::Always => branch(false, words),
                Jump::Link => branch(true, words),
                Jump::Condition(condition) => branch_condition(condition, words),
                Jump::CompareZero(rt) => compare_branch(true, false, words, rt),
                Jump::TestBit { nonzero, bit, rt } => test_branch(nonzero, bit, words, rt),
            };
        }
        Ok(self.words)
    }
}
