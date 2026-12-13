use std::vec::Vec;

use kwemu_decode::{Op, SMP, decode};

use super::fresh;
use crate::emit::Emit;
use crate::flags::{CONDITION_MASKS, FlagKind, Flags, L_FA, L_FB, cond, exact_now, sync, sync_head};
use crate::locals::L_NZCV;
use crate::test_support::member::{MemberSpec, run_member};
use crate::wasm::{I64_EQ, I64_GE_U, LOCAL_GET, LOCAL_SET};

const PC: u64 = 0x1000;
const CMP_X1_X2: u32 = 0xeb02_003f;
const ADDS_W3_W4_W5: u32 = 0x2b05_0083;
const CSEL_EQ: u32 = 0x9a8c_016a;
const ADC_X1_X2_X3: u32 = 0x9a03_0041;
const ADCS_X7_X8_X9: u32 = 0xba09_0107;
const CCMP_REG: u32 = 0xfa42_1024;
const LDR_X0_X1: u32 = 0xf940_0020;
const LDR_LITERAL: u32 = 0x5800_0041;
const ADD_X1_X2_X3: u32 = 0x8b03_0041;
const EQ_MASK: u16 = 0xf0f0;
const NE_MASK: u16 = 0x0f0f;
const ALWAYS_MASK: u16 = 0xffff;
const LITERAL_OFFSET: u64 = 8;
const BLOCK_OPEN_BYTES: usize = 2;
const LITERAL_PREFIX: [u8; 5] = [0x42, 0x88, 0x20, 0x21, 0x06];
const HAND_BACK_PC: [u8; 5] = [0x42, 0x84, 0x20, 0x21, 0x04];
const MANY: usize = 70;
const BOUNDARY: usize = 64;

fn op(word: u32) -> Op {
    decode(word, PC, SMP).op
}

fn flag_ops(words: &[u32]) -> Vec<Op> {
    words.iter().map(|word| op(*word)).collect()
}

fn emitted(spec: &MemberSpec, ops: &[Op]) -> Vec<u8> {
    let mut buffer = fresh();
    let state = run_member(&mut buffer, spec, ops);
    let length = usize::try_from(state[0]).unwrap_or_default();
    buffer[..length].to_vec()
}

fn occurrences(bytes: &[u8], pattern: &[u8]) -> usize {
    bytes.windows(pattern.len()).filter(|window| *window == pattern).count()
}

fn nzcv_writes(bytes: &[u8]) -> usize {
    let [set, local] = [LOCAL_SET, u8::try_from(L_NZCV).unwrap_or_default()];
    occurrences(bytes, &[set, local])
}

#[test]
fn condition_masks_follow_the_architecture() {
    assert_eq!(CONDITION_MASKS[0], EQ_MASK);
    assert_eq!(CONDITION_MASKS[1], NE_MASK);
    assert_eq!(CONDITION_MASKS[14], ALWAYS_MASK);
    assert_eq!(CONDITION_MASKS[15], ALWAYS_MASK);
}

#[test]
fn a_producer_overwritten_before_any_reader_is_dead() {
    let ops = flag_ops(&[CMP_X1_X2, ADDS_W3_W4_W5, CSEL_EQ]);
    let flags = Flags::scan(&ops);
    assert!(flags.is_dead(0));
    assert!(!flags.is_dead(1));
    assert_eq!(flags.last, 0b10);
    assert!(flags.head_dead);
}

#[test]
fn a_memory_op_that_can_hand_back_keeps_the_flags_before_it_live() {
    let ops = flag_ops(&[CMP_X1_X2, LDR_X0_X1, ADDS_W3_W4_W5]);
    let flags = Flags::scan(&ops);
    assert!(!flags.is_dead(0));
    assert_eq!(flags.last, 0b100);
}

#[test]
fn ccmp_is_dead_when_nothing_reads_its_flags_and_keeps_the_producer_alive_otherwise() {
    let flags = Flags::scan(&flag_ops(&[CCMP_REG, ADDS_W3_W4_W5]));
    assert!(flags.is_dead(0));
    let flags = Flags::scan(&flag_ops(&[CMP_X1_X2, CCMP_REG]));
    assert!(!flags.is_dead(0));
    assert_eq!(flags.last, 0b10);
}

#[test]
fn adcs_reads_the_carry_so_the_producer_before_it_is_live_and_it_writes_whatever_follows() {
    let flags = Flags::scan(&flag_ops(&[CMP_X1_X2, ADCS_X7_X8_X9]));
    assert!(!flags.is_dead(0));
    assert!(flags.last & 0b10 != 0);
}

#[test]
fn a_reader_first_means_the_head_is_not_dead() {
    assert!(!Flags::scan(&flag_ops(&[CSEL_EQ, CMP_X1_X2])).head_dead);
    assert!(!Flags::scan(&flag_ops(&[ADD_X1_X2_X3, LDR_X0_X1, CMP_X1_X2])).head_dead);
    assert!(Flags::scan(&flag_ops(&[ADD_X1_X2_X3, CMP_X1_X2])).head_dead);
}

#[test]
fn ops_past_the_sixty_fourth_are_never_marked_and_count_as_readers() {
    let mut words = std::vec![ADD_X1_X2_X3; MANY];
    words[BOUNDARY - 1] = CMP_X1_X2;
    words[BOUNDARY] = CMP_X1_X2;
    let flags = Flags::scan(&flag_ops(&words));
    assert_eq!(flags.dead, 0);
    assert_eq!(flags.last, 1 << (BOUNDARY - 1));
}

#[test]
fn compare_then_select_materialises_the_flags_once_when_they_reach_the_end() {
    let ops = flag_ops(&[CMP_X1_X2, CSEL_EQ]);
    let plain = emitted(&MemberSpec::plain(0), &ops);
    assert_eq!(nzcv_writes(&plain), 1);
}

#[test]
fn a_self_loop_whose_head_writes_flags_first_materialises_only_on_the_stop_path() {
    let ops = flag_ops(&[CMP_X1_X2, CSEL_EQ]);
    let spec = MemberSpec { self_loop: true, ..MemberSpec::plain(0) };
    assert_eq!(nzcv_writes(&emitted(&spec, &ops)), 1);
}

#[test]
fn a_self_loop_that_is_a_region_guest_materialises_like_every_member() {
    let ops = flag_ops(&[CMP_X1_X2, CSEL_EQ]);
    let spec = MemberSpec { self_loop: true, in_region: true, ..MemberSpec::plain(0) };
    assert_eq!(nzcv_writes(&emitted(&spec, &ops)), 1);
}

#[test]
fn a_self_loop_whose_head_reads_flags_syncs_before_the_back_edge_as_well() {
    let ops = flag_ops(&[CSEL_EQ, CMP_X1_X2]);
    let spec = MemberSpec { self_loop: true, ..MemberSpec::plain(0) };
    assert_eq!(nzcv_writes(&emitted(&spec, &ops)), 2);
}

#[test]
fn a_hand_back_between_two_producers_syncs_the_first_on_its_own_path() {
    let ops = flag_ops(&[CMP_X1_X2, LDR_X0_X1, ADDS_W3_W4_W5]);
    let bytes = emitted(&MemberSpec::plain(0), &ops);
    assert_eq!(nzcv_writes(&bytes), 2);
}

#[test]
fn stopping_before_the_consumer_hands_back_with_exact_flags() {
    let ops = flag_ops(&[CMP_X1_X2, CSEL_EQ]);
    let spec = MemberSpec { limit: 1, ..MemberSpec::plain(0) };
    assert_eq!(nzcv_writes(&emitted(&spec, &ops)), 1);
}

#[test]
fn exact_now_declares_the_flags_current_and_sync_then_emits_nothing() {
    let mut buffer = fresh();
    let mut e = Emit::new(&mut buffer, false);
    e.x.alu.kind = FlagKind::Sub;
    e.x.alu.synced = false;
    exact_now(&mut e);
    assert_eq!(
        (e.x.alu.kind, e.x.alu.bk, e.x.alu.ccmp, e.x.alu.synced),
        (FlagKind::Exact, None, false, true)
    );
    sync(&mut e);
    sync_head(&mut e);
    assert_eq!(e.pos, 0);
}

#[test]
fn an_unsynced_state_materialises_on_sync_and_not_on_sync_head_when_the_head_is_dead() {
    let mut buffer = fresh();
    let mut e = Emit::new(&mut buffer, false);
    e.x.alu = Flags { kind: FlagKind::Logic, synced: false, head_dead: true, ..Flags::new() };
    sync_head(&mut e);
    assert_eq!(e.pos, 0);
    sync(&mut e);
    assert!(e.pos > 0);
    assert!(e.x.alu.synced || e.x.alu.kind == FlagKind::Logic);
}

#[test]
fn a_subtract_state_tests_equality_with_one_compare_of_the_two_operands() {
    let mut buffer = fresh();
    let mut e = Emit::new(&mut buffer, false);
    e.x.alu = Flags { kind: FlagKind::Sub, synced: false, ..Flags::new() };
    cond(&mut e, EQ_MASK);
    let [get, fa, fb] =
        [LOCAL_GET, u8::try_from(L_FA).unwrap_or_default(), u8::try_from(L_FB).unwrap_or_default()];
    assert_eq!(&e.bytes()[..e.pos], &[get, fa, get, fb, I64_EQ]);
}

#[test]
fn an_exact_state_tests_the_mask_against_the_nzcv_local() {
    let mut buffer = fresh();
    let mut e = Emit::new(&mut buffer, false);
    cond(&mut e, EQ_MASK);
    assert!(
        e.bytes()[..e.pos]
            .windows(2)
            .any(|pair| pair == [LOCAL_GET, u8::try_from(L_NZCV).unwrap_or_default()])
    );
}

#[test]
fn the_always_condition_is_the_constant_one() {
    let mut buffer = fresh();
    let mut e = Emit::new(&mut buffer, false);
    cond(&mut e, ALWAYS_MASK);
    assert_eq!(&e.bytes()[..e.pos], &[0x41, 0x01]);
}

#[test]
fn a_literal_load_writes_its_absolute_address_through_the_placement_seam() {
    let ops = flag_ops(&[LDR_LITERAL]);
    assert_eq!(ops[0].imm, PC + LITERAL_OFFSET);
    let bytes = emitted(&MemberSpec { pc: PC, ..MemberSpec::plain(0) }, &ops);
    assert_eq!(&bytes[BLOCK_OPEN_BYTES..BLOCK_OPEN_BYTES + LITERAL_PREFIX.len()], &LITERAL_PREFIX);
}

#[test]
fn adc_reads_its_carry_from_a_lazy_subtract_with_one_unsigned_compare() {
    let ops = flag_ops(&[CMP_X1_X2, ADC_X1_X2_X3]);
    let bytes = emitted(&MemberSpec::plain(0), &ops);
    let [get, fa, fb] =
        [LOCAL_GET, u8::try_from(L_FA).unwrap_or_default(), u8::try_from(L_FB).unwrap_or_default()];
    assert_eq!(occurrences(&bytes, &[get, fa, get, fb, I64_GE_U]), 2);
}

#[test]
fn a_hand_back_from_the_tlb_check_writes_the_pc_and_the_op_index() {
    let ops = flag_ops(&[ADD_X1_X2_X3, LDR_X0_X1]);
    let bytes = emitted(&MemberSpec { pc: PC, ..MemberSpec::plain(0) }, &ops);
    assert_eq!(occurrences(&bytes, &HAND_BACK_PC), 1);
}
