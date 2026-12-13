use kwemu_decode::{Kind, decode};
use kwemu_executor::encode::Regs;
use kwemu_executor::encode::branch::{self, KIND_BLR, KIND_BR, KIND_RET};
use kwemu_executor::encode::integer::{self, Arith};
use kwemu_executor::encode::memory::{self, MODE_POST, MODE_PRE, PAIR_OFFSET_KIND, PAIR_POST, PAIR_PRE};
use kwemu_executor::encode::system::{self, SystemRegister};

const PC: u64 = 0x40_0000;
const PLAIN: Arith = Arith { wide: true, subtract: false, flags: false };
const SETTING_FLAGS: Arith = Arith { wide: true, subtract: true, flags: true };

fn kind(word: u32) -> Kind {
    decode(word, PC, false).op.kind
}

fn assert_kinds(cases: &[(u32, Kind)]) {
    for (word, expected) in cases {
        assert_eq!(kind(*word), *expected, "{word:#010x}");
    }
}

#[test]
fn integer_words_decode_to_the_family_they_name() {
    let r = Regs::new(3, 4, 5);
    assert_kinds(&[
        (integer::add_sub_imm(PLAIN, false, 7, r), Kind::AddI),
        (integer::add_sub_imm(SETTING_FLAGS, false, 7, r), Kind::AddsI),
        (integer::logical_imm(true, 0, (1, 0, 7), r), Kind::LogicI),
        (integer::logical_imm(true, 3, (1, 0, 7), r), Kind::AndsI),
        (integer::move_wide(true, 2, 1, 0x1234, 3), Kind::Movi),
        (integer::move_wide(true, 3, 1, 0x1234, 3), Kind::Movk),
        (integer::bitfield(true, 2, (3, 9), r), Kind::Ubfm),
        (integer::bitfield(true, 0, (3, 9), r), Kind::Sbfm),
        (integer::bitfield(true, 1, (3, 9), r), Kind::Bfm),
        (integer::extract(true, 5, r), Kind::Extr),
        (integer::add_sub_shifted(PLAIN, (0, 3), r), Kind::AddsubR),
        (integer::add_sub_shifted(SETTING_FLAGS, (1, 3), r), Kind::AddsubsR),
        (integer::logical_shifted(true, 0, false, (0, 0), r), Kind::LogicR),
        (integer::logical_shifted(true, 3, false, (0, 0), r), Kind::AndsR),
        (integer::add_sub_carry(PLAIN, r), Kind::Adc),
        (integer::conditional_select(true, (0, 0), 3, r), Kind::Csel),
        (integer::conditional_compare(true, true, true, (3, 5), (4, 9)), Kind::Ccmp),
        (integer::variable_shift(true, 0, r), Kind::Lslv),
        (integer::variable_shift(true, 1, r), Kind::Lsrv),
        (integer::variable_shift(true, 2, r), Kind::Asrv),
        (integer::variable_shift(true, 3, r), Kind::Rorv),
        (integer::divide(true, false, r), Kind::Udiv),
        (integer::divide(true, true, r), Kind::Sdiv),
        (integer::multiply_add(true, false, r, 6), Kind::Madd),
        (integer::multiply_long(false, false, r, 6), Kind::Maddl),
        (integer::multiply_high(true, r), Kind::Umulh),
        (integer::multiply_high(false, r), Kind::Smulh),
    ]);
}

#[test]
fn memory_words_decode_to_the_family_they_name() {
    assert_kinds(&[
        (memory::load_store_unsigned(3, false, 1, 2, (4, 3)), Kind::Ldr64I),
        (memory::load_store_unsigned(2, false, 0, 2, (4, 3)), Kind::Str32I),
        (memory::load_store_indexed(3, false, 1, (MODE_POST, 8), (4, 3)), Kind::Ldr64W),
        (memory::load_store_indexed(3, false, 0, (MODE_PRE, -16), (4, 3)), Kind::Str64W),
        (memory::load_store_register(3, false, 1, (3, true), Regs::new(3, 4, 5)), Kind::Ldr64R),
        (memory::load_store_pair(2, false, PAIR_OFFSET_KIND, true, 2, (3, 6, 4)), Kind::Ldp64),
        (memory::load_store_pair(2, false, PAIR_PRE, false, -4, (3, 6, 4)), Kind::Stp64W),
        (memory::load_store_pair(2, false, PAIR_POST, true, 2, (3, 6, 4)), Kind::Ldp64W),
        (memory::load_store_unsigned(0, true, 3, 1, (4, 3)), Kind::LdrQI),
        (memory::load_store_unsigned(0, true, 2, 1, (4, 3)), Kind::StrQI),
        (memory::load_store_pair(2, true, PAIR_OFFSET_KIND, true, 2, (3, 6, 4)), Kind::LdpQ),
    ]);
}

#[test]
fn branch_words_decode_to_the_family_they_name() {
    assert_kinds(&[
        (branch::branch(false, 4), Kind::B),
        (branch::branch(true, 4), Kind::Bl),
        (branch::branch_condition(1, 4), Kind::Bcond),
        (branch::compare_branch(true, false, 4, 3), Kind::Cbz),
        (branch::test_branch(true, 33, 4, 3), Kind::Tbz),
        (branch::branch_register(KIND_BR, 16), Kind::Br),
        (branch::branch_register(KIND_BLR, 16), Kind::Blr),
        (branch::branch_register(KIND_RET, 30), Kind::Br),
        (branch::supervisor_call(0), Kind::Generic),
    ]);
}

#[test]
fn a_branch_encodes_its_target_and_condition() {
    let taken = decode(branch::branch_condition(1, 4), PC, false).op;
    assert_eq!(taken.imm, PC + 4 * 4);
    let backwards = decode(branch::branch(false, -3), PC, false).op;
    assert_eq!(backwards.imm, PC - 3 * 4);
}

#[test]
fn system_words_are_generic_or_nop() {
    assert_kinds(&[
        (system::read_system(SystemRegister::Nzcv, 3), Kind::Generic),
        (system::write_system(SystemRegister::Fpcr, 3), Kind::Generic),
        (system::instruction_cache_invalidate(3), Kind::Generic),
        (system::NOP, Kind::Nop),
    ]);
}

const RD: u8 = 3;
const RN: u8 = 4;
const RM: u8 = 5;
const RA: u8 = 6;
const NO_REGISTER: u8 = 0;
const BYTES_PER_WORD: i64 = 8;
const BYTES_PER_QUAD: i64 = 16;
const MASK_LOW_HALF: u64 = 0xffff;
const MASK_HIGH_SHIFT: u32 = 8;
const CONDITION_COUNT: u32 = 16;
const NZCV_STATES: u32 = 16;

fn op(word: u32) -> kwemu_decode::Op {
    decode(word, PC, false).op
}

fn registers_of(word: u32) -> (u8, u8, u8) {
    let decoded = op(word);
    (decoded.a, decoded.b, decoded.c)
}

#[test]
fn integer_registers_land_in_the_fields_the_translator_reads() {
    let r = Regs::new(3, 4, 5);
    let cases = [
        ("add immediate", integer::add_sub_imm(PLAIN, false, 7, r), (RD, RN, NO_REGISTER)),
        ("subs immediate", integer::add_sub_imm(SETTING_FLAGS, false, 7, r), (RD, RN, NO_REGISTER)),
        ("orr immediate", integer::logical_imm(true, 0, (1, 0, 7), r), (RD, RN, NO_REGISTER)),
        ("ands immediate", integer::logical_imm(true, 3, (1, 0, 7), r), (RD, RN, NO_REGISTER)),
        ("movz", integer::move_wide(true, 2, 1, 0x1234, 3), (RD, NO_REGISTER, NO_REGISTER)),
        ("movk", integer::move_wide(true, 3, 1, 0x1234, 3), (RD, NO_REGISTER, NO_REGISTER)),
        ("ubfm", integer::bitfield(true, 2, (3, 9), r), (RD, RN, NO_REGISTER)),
        ("sbfm", integer::bitfield(true, 0, (3, 9), r), (RD, RN, NO_REGISTER)),
        ("bfm", integer::bitfield(true, 1, (3, 9), r), (RD, RN, NO_REGISTER)),
        ("extr", integer::extract(true, 5, r), (RD, RN, RM)),
        ("add shifted", integer::add_sub_shifted(PLAIN, (0, 3), r), (RD, RN, RM)),
        ("subs shifted", integer::add_sub_shifted(SETTING_FLAGS, (1, 3), r), (RD, RN, RM)),
        ("orr shifted", integer::logical_shifted(true, 0, false, (0, 0), r), (RD, RN, RM)),
        ("ands shifted", integer::logical_shifted(true, 3, false, (0, 0), r), (RD, RN, RM)),
        ("adc", integer::add_sub_carry(PLAIN, r), (RD, RN, RM)),
        ("csel", integer::conditional_select(true, (0, 0), 3, r), (RD, RN, RM)),
        ("lslv", integer::variable_shift(true, 0, r), (RD, RN, RM)),
        ("lsrv", integer::variable_shift(true, 1, r), (RD, RN, RM)),
        ("asrv", integer::variable_shift(true, 2, r), (RD, RN, RM)),
        ("rorv", integer::variable_shift(true, 3, r), (RD, RN, RM)),
        ("udiv", integer::divide(true, false, r), (RD, RN, RM)),
        ("sdiv", integer::divide(true, true, r), (RD, RN, RM)),
        ("madd", integer::multiply_add(true, false, r, 6), (RD, RN, RM)),
        ("umaddl", integer::multiply_long(false, false, r, 6), (RD, RN, RM)),
        ("umulh", integer::multiply_high(true, r), (RD, RN, RM)),
        ("smulh", integer::multiply_high(false, r), (RD, RN, RM)),
        ("rev", integer::one_source(true, 3, r), (RD, RN, NO_REGISTER)),
    ];
    for (name, word, expected) in cases {
        assert_eq!(registers_of(word), expected, "{name} {word:#010x}");
    }
}

#[test]
fn the_multiply_accumulator_and_the_conditional_compare_operand_survive_decoding() {
    let r = Regs::new(3, 4, 5);
    assert_eq!(op(integer::multiply_add(true, false, r, RA.into())).d, RA);
    assert_eq!(op(integer::multiply_long(false, false, r, RA.into())).d, RA);
    assert_eq!(op(integer::conditional_compare(true, true, true, (3, 5), (4, 9))).b, RN);
    assert_eq!(op(integer::extract(true, 5, r)).d, 5);
}

#[test]
fn memory_registers_land_in_the_fields_the_translator_reads() {
    let single = (RD, RN, NO_REGISTER);
    let pair = (RD, RN, RA);
    let register = (RD, RN, RM);
    let cases = [
        ("ldr unsigned", memory::load_store_unsigned(3, false, 1, 2, (4, 3)), single),
        ("str unsigned", memory::load_store_unsigned(2, false, 0, 2, (4, 3)), single),
        ("ldr post", memory::load_store_indexed(3, false, 1, (MODE_POST, 8), (4, 3)), single),
        ("str pre", memory::load_store_indexed(3, false, 0, (MODE_PRE, -16), (4, 3)), single),
        ("ldr register", memory::load_store_register(3, false, 1, (3, true), Regs::new(3, 4, 5)), register),
        ("ldp offset", memory::load_store_pair(2, false, PAIR_OFFSET_KIND, true, 2, (3, 6, 4)), pair),
        ("stp pre", memory::load_store_pair(2, false, PAIR_PRE, false, -4, (3, 6, 4)), pair),
        ("ldp post", memory::load_store_pair(2, false, PAIR_POST, true, 2, (3, 6, 4)), pair),
    ];
    for (name, word, expected) in cases {
        assert_eq!(registers_of(word), expected, "{name} {word:#010x}");
    }
}

#[test]
fn vector_memory_registers_land_in_two_slots_each_after_the_integer_registers() {
    const SECOND_VECTOR: u8 = 6;
    const SLOTS_PER_VECTOR: u8 = 2;
    let first_slot = op(memory::load_store_unsigned(0, true, 3, 1, (4, 0))).a;
    let single = op(memory::load_store_unsigned(0, true, 3, 1, (4, 3)));
    assert_eq!((single.a, single.b), (first_slot + SLOTS_PER_VECTOR * RD, RN));
    let pair = op(memory::load_store_pair(2, true, PAIR_OFFSET_KIND, true, 2, (3, 6, 4)));
    assert_eq!(
        (pair.a, pair.b, pair.c),
        (first_slot + SLOTS_PER_VECTOR * RD, RN, first_slot + SLOTS_PER_VECTOR * SECOND_VECTOR)
    );
}

#[test]
fn memory_offsets_are_scaled_by_the_access_size() {
    let double = BYTES_PER_WORD.unsigned_abs();
    let quad = BYTES_PER_QUAD.unsigned_abs();
    let imm = |word: u32| op(word).imm;
    assert_eq!(imm(memory::load_store_unsigned(3, false, 1, 2, (4, 3))), 2 * double);
    assert_eq!(imm(memory::load_store_unsigned(2, false, 0, 2, (4, 3))), 2 * 4);
    assert_eq!(imm(memory::load_store_unsigned(1, false, 0, 3, (4, 3))), 3 * 2);
    assert_eq!(imm(memory::load_store_unsigned(0, false, 0, 5, (4, 3))), 5);
    assert_eq!(imm(memory::load_store_unsigned(0, true, 3, 1, (4, 3))), quad);
    assert_eq!(imm(memory::load_store_indexed(3, false, 1, (MODE_POST, 8), (4, 3))), double);
    assert_eq!(
        imm(memory::load_store_indexed(3, false, 0, (MODE_PRE, -16), (4, 3))),
        (-BYTES_PER_QUAD).cast_unsigned()
    );
    assert_eq!(imm(memory::load_store_pair(2, false, PAIR_OFFSET_KIND, true, 2, (3, 6, 4))), 2 * double);
    assert_eq!(
        imm(memory::load_store_pair(2, false, PAIR_PRE, false, -4, (3, 6, 4))),
        (-4 * BYTES_PER_WORD).cast_unsigned()
    );
    assert_eq!(imm(memory::load_store_pair(2, true, PAIR_OFFSET_KIND, true, 2, (3, 6, 4))), 2 * quad);
}

#[test]
fn integer_immediates_land_in_the_imm_field() {
    let r = Regs::new(3, 4, 5);
    assert_eq!(op(integer::add_sub_imm(PLAIN, false, 7, r)).imm, 7);
    assert_eq!(
        op(integer::add_sub_imm(Arith { wide: true, subtract: true, flags: false }, false, 7, r)).imm,
        (-7_i64).cast_unsigned()
    );
    assert_eq!(op(integer::add_sub_imm(PLAIN, true, 7, r)).imm, 7 << 12);
    assert_eq!(op(integer::move_wide(true, 2, 1, 0x1234, 3)).imm, 0x1234 << 16);
    assert_eq!(op(integer::move_wide(true, 2, 3, 0x1234, 3)).imm, 0x1234 << 48);
}

fn condition_holds(condition: u32, nzcv: u32) -> bool {
    let (n, z, c, v) = (nzcv & 8 != 0, nzcv & 4 != 0, nzcv & 2 != 0, nzcv & 1 != 0);
    match condition {
        0 => z,
        1 => !z,
        2 => c,
        3 => !c,
        4 => n,
        5 => !n,
        6 => v,
        7 => !v,
        8 => c && !z,
        9 => !c || z,
        10 => n == v,
        11 => n != v,
        12 => !z && n == v,
        13 => z || n != v,
        _ => true,
    }
}

fn mask_of(op: &kwemu_decode::Op, selector: ConditionField) -> u64 {
    match selector {
        ConditionField::Imm => op.imm & MASK_LOW_HALF,
        ConditionField::Bytes => u64::from(op.d) | (u64::from(op.e) << MASK_HIGH_SHIFT),
    }
}

#[derive(Clone, Copy)]
enum ConditionField {
    Imm,
    Bytes,
}

#[test]
fn every_condition_reaches_the_decoded_op_as_the_states_that_satisfy_it() {
    let r = Regs::new(3, 4, 5);
    for condition in 0..CONDITION_COUNT {
        let expected: u64 =
            (0..NZCV_STATES).filter(|nzcv| condition_holds(condition, *nzcv)).map(|nzcv| 1_u64 << nzcv).sum();
        let words = [
            ("csel", op(integer::conditional_select(true, (0, 0), condition, r)), ConditionField::Imm),
            (
                "ccmp",
                op(integer::conditional_compare(true, true, true, (condition, 5), (4, 9))),
                ConditionField::Imm,
            ),
            ("b.cond", op(branch::branch_condition(condition, 4)), ConditionField::Bytes),
        ];
        for (name, decoded, field) in words {
            assert_eq!(mask_of(&decoded, field), expected, "{name} condition {condition}");
        }
    }
}

#[test]
fn branch_registers_bits_and_targets_land_in_their_fields() {
    assert_eq!(registers_of(branch::compare_branch(true, false, 4, 3)).0, RD);
    assert_eq!(registers_of(branch::test_branch(true, 33, 4, 3)).0, RD);
    assert_eq!(op(branch::test_branch(true, 33, 4, 3)).d, 33);
    assert_eq!(registers_of(branch::branch_register(KIND_BR, 16)).1, 16);
    assert_eq!(registers_of(branch::branch_register(KIND_BLR, 16)).1, 16);
    assert_eq!(registers_of(branch::branch_register(KIND_RET, 30)).1, 30);
}
