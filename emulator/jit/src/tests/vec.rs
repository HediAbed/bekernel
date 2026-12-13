use kwemu_state::isa::{Feature, IMPLEMENTED, Isa};

use crate::families::vec::decode::decode;
use crate::families::vec::kind::{Kind, V};
use crate::families::vec::opcode::{DOUBLE, EXTRACT_S, MUL};
use crate::families::vec::select::{
    BSL_BIF, BSL_BIT, BSL_BSL, IMMLOG_BIC, IMMLOG_ORR, MEM_POST_IMMEDIATE, MEM_POST_REGISTER, PAIR_OFFSET,
    SHIFT_ZERO_RESULT, SHUF_VD_VN, SHUF_VN_VM, SHUF_VN_VN, SHUF_VN_ZERO, SIZE_B, SIZE_D, SIZE_S,
};
use crate::families::vec::usage::{enabled, usage};
use crate::simd::{F32X4_ADD, I8X16_POPCNT, I32X4_ADD, I64X2_ADD};
use crate::usage::{Use, rd, wr};
use kwemu_state::frame::{FIRST_VECTOR_SLOT, ZR_SLOT};

const ADD_4S: u32 = 0x4ea2_8420;
const ADD_D_SCALAR: u32 = 0x5ee2_8420;
const ADD_2D_NARROW: u32 = 0x0ee2_8420;
const FADD_4S: u32 = 0x4e22_d420;
const FADD_2D: u32 = 0x4e62_d420;
const ZIP1_4S: u32 = 0x4e82_3820;
const EXT_8B_3: u32 = 0x2e02_1820;
const REV64_16B: u32 = 0x4e20_0820;
const CNT_16B: u32 = 0x4e20_5820;
const SSHR_2D_64: u32 = 0x4f40_0420;
const USHR_2D_64: u32 = 0x6f40_0420;
const MUL_4S_ELEMENT_3: u32 = 0x4fa2_8820;
const TBL_16B: u32 = 0x4e02_0020;
const TBX_2: u32 = 0x4e02_3020;
const LD1_4_POST_IMMEDIATE: u32 = 0x4cdf_2020;
const LD1_4_POST_REGISTER: u32 = 0x4cc3_2020;
const LD1_1: u32 = 0x4c40_7020;
const LD1R_4S: u32 = 0x4d40_c820;
const LD1_LANE_S_1: u32 = 0x0d40_9020;
const LDP_D_MINUS_16: u32 = 0x6d7f_0440;
const STP_S: u32 = 0x2d00_0440;
const STP_Q: u32 = 0xad00_0440;
const LDP_Q_PLUS_16: u32 = 0xad40_8440;
const QUAD_SIZE: u8 = 4;
const AESE: u32 = 0x4e28_4820;
const SHA1H: u32 = 0x5e28_0820;
const SHA512H: u32 = 0xce62_8020;
const SHA512SU0: u32 = 0xcec0_8020;
const PMULL_1Q: u32 = 0x0ee2_e020;
const ORR_4S_0X20: u32 = 0x4f01_1400;
const BIC_4S_0X20: u32 = 0x6f01_1400;
const MOVI_4S: u32 = 0x4f01_0400;
const BSL_16B: u32 = 0x6e62_1c20;
const BIT_16B: u32 = 0x6ea2_1c20;
const BIF_16B: u32 = 0x6ee2_1c20;
const AND_16B: u32 = 0x4e22_1c20;
const INS_ELEMENT: u32 = 0x6e02_1c20;
const SMOV_B: u32 = 0x0e01_2c20;
const SMOV_B_TO_ZR: u32 = 0x0e01_2c3f;
const INS_GENERAL_H: u32 = 0x4e02_1fe0;
const DUP_SCALAR_S: u32 = 0x5e0c_0420;
const ADDP_SCALAR: u32 = 0x5ef1_b820;
const NOT_SCALAR_REGISTER: u32 = 0x1e20_4020;

fn simd(raw: u32) -> Option<V> {
    decode(true, raw)
}

fn found(raw: u32) -> V {
    simd(raw).unwrap_or(V::new(Kind::Bin))
}

fn vector_reads(registers: &[u8]) -> u32 {
    registers.iter().fold(0, |mask, register| mask | (1 << register))
}

#[test]
fn vector_decode_needs_the_simd_capability() {
    assert_eq!(decode(false, ADD_4S), None);
    assert!(decode(true, ADD_4S).is_some());
}

#[test]
fn integer_three_same_picks_the_lane_op_of_the_size() {
    let v = found(ADD_4S);
    assert_eq!((v.k, v.d, v.n, v.m, v.q, v.size, v.code), (Kind::Bin, 0, 1, 2, true, SIZE_S, I32X4_ADD));
}

#[test]
fn scalar_three_same_is_one_unfilled_d_lane() {
    let v = found(ADD_D_SCALAR);
    assert_eq!((v.k, v.q, v.size, v.code), (Kind::Bin, false, SIZE_D, I64X2_ADD));
    assert_eq!(simd(ADD_2D_NARROW), None);
}

#[test]
fn fp_three_same_keeps_the_word_for_the_slow_path() {
    let single = found(FADD_4S);
    assert_eq!(
        (single.k, single.size, single.code, single.imm),
        (Kind::FpBin, SIZE_S, F32X4_ADD, u64::from(FADD_4S))
    );
    let double = found(FADD_2D);
    assert_eq!((double.size, double.code), (SIZE_D, DOUBLE.add));
}

#[test]
fn zip_and_ext_become_numbered_byte_shuffles() {
    let zip = found(ZIP1_4S);
    assert_eq!(zip.idx, [0, 1, 2, 3, 16, 17, 18, 19, 4, 5, 6, 7, 20, 21, 22, 23]);
    assert_eq!(zip.x, SHUF_VN_VM);
    let ext = found(EXT_8B_3);
    assert_eq!(ext.idx, [3, 4, 5, 6, 7, 16, 17, 18, 0, 0, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn reverse_and_count_use_their_own_forms() {
    let rev = found(REV64_16B);
    assert_eq!((rev.k, rev.x), (Kind::Shuf, SHUF_VN_VN));
    assert_eq!(rev.idx, [7, 6, 5, 4, 3, 2, 1, 0, 15, 14, 13, 12, 11, 10, 9, 8]);
    assert_eq!((found(CNT_16B).k, found(CNT_16B).code), (Kind::Un, I8X16_POPCNT));
}

#[test]
fn shift_by_the_element_size_is_marked_for_unsigned_and_clamped_for_signed() {
    let signed = found(SSHR_2D_64);
    assert_eq!((signed.k, signed.sh, signed.x), (Kind::Shift, 63, 0));
    let unsigned = found(USHR_2D_64);
    assert_eq!((unsigned.sh, unsigned.x), (0, SHIFT_ZERO_RESULT));
}

#[test]
fn by_element_broadcasts_the_indexed_element() {
    let v = found(MUL_4S_ELEMENT_3);
    assert_eq!((v.k, v.code, v.bc), (Kind::Bin, MUL[usize::from(SIZE_S)], true));
    assert_eq!(v.bidx, [12, 13, 14, 15, 12, 13, 14, 15, 12, 13, 14, 15, 12, 13, 14, 15]);
}

#[test]
fn table_lookups_count_their_registers() {
    let tbl = found(TBL_16B);
    assert_eq!((tbl.k, tbl.sh, tbl.x), (Kind::Tbl, 1, 0));
    let tbx = found(TBX_2);
    assert_eq!((tbx.sh, tbx.x), (2, 1));
}

#[test]
fn structure_loads_pick_the_writeback_form() {
    let immediate = found(LD1_4_POST_IMMEDIATE);
    assert_eq!(
        (immediate.k, immediate.sh, immediate.x, immediate.imm),
        (Kind::Ld1, 4, MEM_POST_IMMEDIATE, 64)
    );
    let register = found(LD1_4_POST_REGISTER);
    assert_eq!((register.x, register.m), (MEM_POST_REGISTER, 3));
    assert_eq!(found(LD1_1).x, 0);
}

#[test]
fn single_structure_forms_carry_lane_and_size() {
    let replicate = found(LD1R_4S);
    assert_eq!((replicate.k, replicate.size, replicate.idx[0]), (Kind::Ld1r, SIZE_S, 0));
    let lane = found(LD1_LANE_S_1);
    assert_eq!((lane.k, lane.size, lane.idx[0], lane.sh), (Kind::Ld1s, SIZE_S, 1, 1));
}

#[test]
fn pair_forms_scale_the_offset_by_the_register_size() {
    let load = found(LDP_D_MINUS_16);
    assert_eq!((load.k, load.size, load.x, load.m), (Kind::Ldpv, SIZE_D, PAIR_OFFSET, 1));
    assert_eq!(load.imm, (-16_i64).cast_unsigned());
    let store = found(STP_S);
    assert_eq!((store.k, store.size, store.imm), (Kind::Stpv, SIZE_S, 0));
}

#[test]
fn crypto_forms_name_their_feature() {
    assert_eq!((found(AESE).k, found(AESE).feat), (Kind::Aese, Some(Feature::Aes)));
    assert_eq!((found(SHA1H).k, found(SHA1H).feat), (Kind::Sha1h, Some(Feature::Sha1)));
    assert_eq!((found(SHA512H).k, found(SHA512H).feat), (Kind::Sha512h, Some(Feature::Sha512)));
    assert_eq!((found(SHA512SU0).k, found(SHA512SU0).feat), (Kind::Sha512su0, Some(Feature::Sha512)));
    assert_eq!((found(PMULL_1Q).k, found(PMULL_1Q).feat), (Kind::Pmull, Some(Feature::Pmull)));
}

#[test]
fn immediate_logic_expands_the_constant_and_leaves_moves_alone() {
    let orr = found(ORR_4S_0X20);
    assert_eq!((orr.k, orr.x, orr.imm), (Kind::Immlog, IMMLOG_ORR, 0x0000_0020_0000_0020));
    assert_eq!(found(BIC_4S_0X20).x, IMMLOG_BIC);
    assert_eq!(simd(MOVI_4S), None);
}

#[test]
fn bit_select_family_skips_the_plain_logic_ops() {
    assert_eq!(found(BSL_16B).x, BSL_BSL);
    assert_eq!(found(BIT_16B).x, BSL_BIT);
    assert_eq!(found(BIF_16B).x, BSL_BIF);
    assert_eq!(simd(AND_16B), None);
}

#[test]
fn element_moves_decode_to_their_source_form() {
    let insert = found(INS_ELEMENT);
    assert_eq!((insert.k, insert.x), (Kind::Shuf, SHUF_VD_VN));
    assert_eq!(insert.idx[..4], [18, 19, 2, 3]);
    let smov = found(SMOV_B);
    assert_eq!((smov.k, smov.code, smov.sh, smov.x), (Kind::Smov, EXTRACT_S[usize::from(SIZE_B)], 0, 0));
    assert_eq!(found(INS_GENERAL_H).k, Kind::Insx);
    let scalar = found(DUP_SCALAR_S);
    assert_eq!((scalar.x, scalar.q), (SHUF_VN_ZERO, true));
    assert_eq!(scalar.idx[..5], [4, 5, 6, 7, 16]);
    assert_eq!(found(ADDP_SCALAR).k, Kind::Paird);
    assert_eq!(simd(NOT_SCALAR_REGISTER), None);
}

#[test]
fn vector_usage_reads_sources_and_writes_the_destination() {
    let add = usage(&found(ADD_4S));
    assert_eq!((add.vread, add.vwrite), (vector_reads(&[1, 2]), vector_reads(&[0])));
    let table = usage(&found(TBX_2));
    assert_eq!(table.vread, vector_reads(&[0, 1, 2]));
    let accumulate = usage(&found(BSL_16B));
    assert_eq!(accumulate.vread, vector_reads(&[0, 1, 2]));
}

#[test]
fn memory_usage_includes_the_base_and_the_writeback() {
    let load = usage(&found(LD1_4_POST_REGISTER));
    assert_eq!(load.read, 0b1010 | 0b10);
    assert_eq!(load.write, 0b10);
    assert_eq!(load.vwrite, vector_reads(&[0, 1, 2, 3]));
    let store = usage(&found(STP_S));
    assert_eq!((store.read, store.write, store.vread), (1 << 2, 0, vector_reads(&[0, 1])));
}

#[test]
fn scalar_register_usage_maps_register_31_to_the_zero_register() {
    let smov = found(SMOV_B_TO_ZR);
    assert_eq!(usage(&smov), rd(FIRST_VECTOR_SLOT.wrapping_add(2)).with(wr(ZR_SLOT)));
    assert_eq!(usage(&found(INS_GENERAL_H)).read, 0);
    assert_eq!(usage(&found(INS_GENERAL_H)), Use { vread: 1, vwrite: 1, ..Use::default() }.with(rd(ZR_SLOT)));
}

#[test]
fn enabled_follows_the_capability_and_the_isa_bit_of_the_feature() {
    let aes = found(AESE);
    let all = Isa(IMPLEMENTED);
    assert!(enabled(true, all, &aes));
    assert!(!enabled(false, all, &aes));
    assert!(!enabled(true, Isa(IMPLEMENTED & !Feature::Aes.bit()), &aes));
    assert!(!enabled(true, Isa(Feature::Sha1.bit()), &aes));
    assert!(enabled(true, Isa(0), &found(ADD_4S)));
    assert!(!enabled(false, Isa(0), &found(ADD_4S)));
}

#[test]
fn quad_pairs_keep_the_size_the_emitter_expects() {
    let load = found(LDP_Q_PLUS_16);
    assert_eq!((load.k, load.size, load.imm), (Kind::Ldpv, QUAD_SIZE, 16));
    assert_eq!(found(STP_Q).k, Kind::Stpv);
}

#[test]
fn quad_pair_words_are_memory_ops_and_never_generic() {
    use kwemu_decode::{Kind as OpKind, decode as decode_op};

    const QUAD_PAIR_BASE: u32 = 0xac00_0000;
    const INDEXING_SHIFT: u32 = 23;
    const LOAD_BIT: u32 = 1 << 22;
    const OFFSETS: [u32; 3] = [0, 0x7f, 0x40];
    for indexing in 0..4_u32 {
        for load in [0, LOAD_BIT] {
            for offset in OFFSETS {
                let word = QUAD_PAIR_BASE | (indexing << INDEXING_SHIFT) | load | (offset << 15) | 0x0440;
                let kind = decode_op(word, 0, true).op.kind;
                assert!(
                    matches!(kind, OpKind::LdpQ | OpKind::LdpQW | OpKind::StpQ | OpKind::StpQW),
                    "{word:08x} {kind:?}"
                );
            }
        }
    }
}
