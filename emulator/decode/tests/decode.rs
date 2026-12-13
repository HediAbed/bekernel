mod golden;

use golden::{GOLDEN, GOLDEN_PC, ZERO_LOADS};
use kwemu_decode::{Decoded, Kind, Op, decode, load_into_zero, pc_relative_target};

const KIND_COUNT: usize = 90;
const TIER_ONLY_KINDS: [Kind; 6] = [Kind::BcondX, Kind::CbzX, Kind::TbzX, Kind::BF, Kind::BlF, Kind::Goto];
const STACK_SLOT: u8 = 31;
const ZERO_SLOT: u8 = 32;
const DMB_ISH: u32 = 0xd503_3bbf;
const DSB_SY: u32 = 0xd503_3f9f;
const ISB: u32 = 0xd503_3fdf;
const HINT_NOP: u32 = 0xd503_201f;
const ADD_X0_SP_1: u32 = 0x9100_07e0;
const ADD_XZR_X0_X1: u32 = 0x8b01_001f;
const SUBS_XZR_X0_1: u32 = 0xf100_041f;
const CBZ_X0_PLUS_8: u32 = 0xb400_0040;
const TBNZ_W3_BIT5: u32 = 0x3728_0043;
const B_MINUS_4: u32 = 0x17ff_ffff;
const ADR_X5_PLUS_4: u32 = 0x1000_0025;
const ADRP_X5: u32 = 0xb000_0005;
const SVC_0: u32 = 0xd400_0001;
const MOVZ_X5_1: u32 = 0xd280_0025;
const PAGE_BYTES: u64 = 0x1000;
const PAGE_DELTAS: [u64; 3] = [PAGE_BYTES, 0x40 * PAGE_BYTES, 0_u64.wrapping_sub(PAGE_BYTES)];
const UDF_0: u32 = 0;
const FADD_D0: u32 = 0x1e62_2800;
const LDXR_X0: u32 = 0xc85f_7c00;
const PAGE_END_PC: u64 = 0x40_0ffc;
const NEXT_PAGE: u64 = 0x40_1000;
const LAST_PC: u64 = u64::MAX - 3;
const LDR_X1_SP_8: u32 = 0xf940_07e1;
const MRS_X2_TPIDR_EL0: u32 = 0xd53b_d042;
const MSR_TPIDR_EL0_X2: u32 = 0xd51b_d042;
const MRS_X2_CNTVCT_EL0: u32 = 0xd53b_e042;
const TPIDR_SLOT: u8 = 35;
const BCOND_EQ_PLUS_8: u32 = 0x5400_0040;
const EQ_MASK_LOW: u8 = 0xf0;

fn up(word: u32) -> Decoded {
    decode(word, GOLDEN_PC, false)
}

fn smp(word: u32) -> Decoded {
    decode(word, GOLDEN_PC, true)
}

#[test]
fn decodes_every_pinned_word_as_recorded() {
    for golden in &GOLDEN {
        let decoded = up(golden.word);
        assert_eq!(decoded, Decoded { op: golden.op, ends: golden.ends }, "{:#010x}", golden.word);
    }
}

#[test]
fn pins_every_op_kind_the_decoder_produces() {
    let mut pinned = [false; KIND_COUNT];
    for golden in &GOLDEN {
        pinned[golden.op.kind as usize] = true;
    }
    for kind in TIER_ONLY_KINDS {
        assert!(!pinned[kind as usize], "{kind:?} is made by the block builder, not the decoder");
        pinned[kind as usize] = true;
    }
    let unpinned: Vec<usize> = (0..KIND_COUNT).filter(|index| !pinned[*index]).collect();
    assert_eq!(unpinned, Vec::<usize>::new());
}

#[test]
fn finds_the_loads_into_the_zero_register() {
    for load in &ZERO_LOADS {
        assert_eq!(load_into_zero(load.word, GOLDEN_PC), Some(load.op), "{:#010x}", load.word);
        assert_eq!(up(load.word).op.kind, Kind::Generic, "{:#010x} stays generic in the tier", load.word);
    }
    assert_eq!(load_into_zero(LDR_X1_SP_8, GOLDEN_PC), None);
    assert_eq!(load_into_zero(HINT_NOP, GOLDEN_PC), None);
}

#[test]
fn barriers_are_free_on_one_cpu_and_left_to_the_reference_on_several() {
    for barrier in [DMB_ISH, DSB_SY] {
        assert_eq!(up(barrier), Decoded::nop(), "{barrier:#010x}");
        assert_eq!(smp(barrier), Decoded::generic(barrier, GOLDEN_PC, false), "{barrier:#010x}");
    }
    assert_eq!(up(ISB), Decoded::generic(ISB, GOLDEN_PC, true));
    assert_eq!(smp(ISB), up(ISB));
    assert_eq!(up(HINT_NOP), smp(HINT_NOP));
}

#[test]
fn resolves_register_thirty_one_to_the_stack_pointer_or_the_zero_register() {
    assert_eq!(up(ADD_X0_SP_1).op.b, STACK_SLOT);
    assert_eq!(up(ADD_XZR_X0_X1), Decoded::nop());
    let compare = up(SUBS_XZR_X0_1).op;
    assert_eq!((compare.kind, compare.a, compare.f), (Kind::AddsI, ZERO_SLOT, 0));
}

#[test]
fn makes_branch_targets_and_pc_relative_addresses_absolute() {
    let compare = decode(CBZ_X0_PLUS_8, PAGE_END_PC, false);
    assert!(compare.ends);
    assert_eq!((compare.op.kind, compare.op.imm), (Kind::Cbz, PAGE_END_PC + 8));
    assert_eq!(decode(B_MINUS_4, 0, false).op.imm, 0_u64.wrapping_sub(4));
    assert_eq!(decode(B_MINUS_4, LAST_PC, false).op.imm, LAST_PC - 4);
    assert_eq!(decode(ADR_X5_PLUS_4, PAGE_END_PC, false).op.imm, PAGE_END_PC + 4);
    assert_eq!(decode(ADRP_X5, PAGE_END_PC, false).op.imm, NEXT_PAGE);
    let test = decode(TBNZ_W3_BIT5, GOLDEN_PC, false);
    assert_eq!((test.op.kind, test.op.d, test.op.e, test.op.imm), (Kind::Tbz, 5, 1, GOLDEN_PC + 8));
}

#[test]
fn rebuilds_the_address_of_adr_and_adrp_from_the_word_and_the_pc() {
    for word in [ADR_X5_PLUS_4, ADRP_X5] {
        for pc in [GOLDEN_PC, PAGE_END_PC, NEXT_PAGE] {
            assert_eq!(
                pc_relative_target(word, pc),
                Some(decode(word, pc, false).op.imm),
                "{word:#010x} at {pc:#x}"
            );
        }
    }
    assert_eq!(pc_relative_target(MOVZ_X5_1, GOLDEN_PC), None);
    assert_eq!(pc_relative_target(ADD_X0_SP_1, GOLDEN_PC), None);
    assert_eq!(pc_relative_target(CBZ_X0_PLUS_8, GOLDEN_PC), None);
}

#[test]
fn an_address_moves_with_the_page_the_instruction_is_on() {
    for word in [ADR_X5_PLUS_4, ADRP_X5] {
        let base = pc_relative_target(word, GOLDEN_PC).unwrap();
        for delta in PAGE_DELTAS {
            assert_eq!(
                pc_relative_target(word, GOLDEN_PC.wrapping_add(delta)),
                Some(base.wrapping_add(delta)),
                "{word:#010x} moved by {delta:#x}"
            );
        }
    }
}

#[test]
fn ends_a_block_on_branches_and_on_unallocated_space_only() {
    for word in [SVC_0, UDF_0, B_MINUS_4, CBZ_X0_PLUS_8, BCOND_EQ_PLUS_8] {
        assert!(up(word).ends, "{word:#010x}");
    }
    for word in [FADD_D0, LDXR_X0, HINT_NOP, ADD_X0_SP_1] {
        assert!(!up(word).ends, "{word:#010x}");
    }
}

#[test]
fn turns_conditions_into_sixteen_bit_masks() {
    let branch = up(BCOND_EQ_PLUS_8).op;
    assert_eq!((branch.kind, branch.d, branch.e), (Kind::Bcond, EQ_MASK_LOW, EQ_MASK_LOW));
}

#[test]
fn moves_the_thread_pointer_register_through_a_slot() {
    assert_eq!(up(MRS_X2_TPIDR_EL0).op, Op { a: 2, b: TPIDR_SLOT, imm: u64::MAX, ..Op::of(Kind::Mov) });
    assert_eq!(up(MSR_TPIDR_EL0_X2).op, Op { a: TPIDR_SLOT, b: 2, imm: u64::MAX, ..Op::of(Kind::Mov) });
    assert_eq!(up(MRS_X2_CNTVCT_EL0).op.kind, Kind::Generic);
}
