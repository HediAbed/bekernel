#![allow(clippy::unwrap_used)]

use std::fmt::Write;

use kwemu_exec::shared::quad_lanes::{from_halves, from_words, halves, words};
use kwemu_exec::testing::Machine;
use kwemu_state::{Exit, Feature, TrapKind};

const START: u64 = 0x4000;
const SEED: u128 = 0x0123_4567_89ab_cdef_fedc_ba98_7654_3210;
const SECOND: u64 = 0x1234_5678_9abc_def0;

const AESE: u32 = 0x4e28_4820;
const AESD: u32 = 0x4e28_5820;
const AESMC: u32 = 0x4e28_6820;
const AESIMC: u32 = 0x4e28_7820;
const SHA1C: u32 = 0x5e02_0020;
const SHA1P: u32 = 0x5e02_1020;
const SHA1M: u32 = 0x5e02_2020;
const SHA1SU0: u32 = 0x5e02_3020;
const SHA1H: u32 = 0x5e28_0820;
const SHA1SU1: u32 = 0x5e28_1820;
const SHA256H: u32 = 0x5e02_4020;
const SHA256H2: u32 = 0x5e02_5020;
const SHA256SU1: u32 = 0x5e02_6020;
const SHA256SU0: u32 = 0x5e28_2820;
const SHA512H: u32 = 0xce62_8020;
const SHA512H2: u32 = 0xce62_8420;
const SHA512SU1: u32 = 0xce62_8820;
const SHA512SU0: u32 = 0xcec0_8020;
const EOR3: u32 = 0xce02_0c20;
const BCAX: u32 = 0xce22_0c20;
const RAX1: u32 = 0xce62_8c20;
const XAR_7: u32 = 0xce82_1c20;

const GATED: [(u32, Feature); 22] = [
    (AESE, Feature::Aes),
    (AESD, Feature::Aes),
    (AESMC, Feature::Aes),
    (AESIMC, Feature::Aes),
    (SHA1C, Feature::Sha1),
    (SHA1P, Feature::Sha1),
    (SHA1M, Feature::Sha1),
    (SHA1SU0, Feature::Sha1),
    (SHA1H, Feature::Sha1),
    (SHA1SU1, Feature::Sha1),
    (SHA256H, Feature::Sha2),
    (SHA256H2, Feature::Sha2),
    (SHA256SU1, Feature::Sha2),
    (SHA256SU0, Feature::Sha2),
    (SHA512H, Feature::Sha512),
    (SHA512H2, Feature::Sha512),
    (SHA512SU1, Feature::Sha512),
    (SHA512SU0, Feature::Sha512),
    (EOR3, Feature::Sha3),
    (BCAX, Feature::Sha3),
    (RAX1, Feature::Sha3),
    (XAR_7, Feature::Sha3),
];

const RESERVED: [u32; 27] = [
    0x4e68_4820,
    0x4e28_0820,
    0x4e28_1820,
    0x4e28_3820,
    0x4e28_8820,
    0x5e02_7020,
    0x5e42_0020,
    0x5e28_3820,
    0x5e28_4820,
    0x5e68_0820,
    0xce60_c020,
    0xce60_c420,
    0xce60_c820,
    0xce60_cc20,
    0xce60_9020,
    0xce60_a020,
    0xcec0_8820,
    0xcec0_8c20,
    0xce42_0c20,
    0xce62_0c20,
    0xce02_8c20,
    0xce62_cc20,
    0xcec0_8420,
    0xce60_4020,
    0xcf00_0000,
    0xcea0_0000,
    0x5e28_5820,
];

fn machine() -> Machine {
    let mut machine = Machine::new(0);
    machine.regs.pc = START;
    for (index, register) in machine.regs.v.iter_mut().enumerate() {
        *register = SEED.wrapping_add(index as u128).into();
    }
    machine.regs.x[1] = 0xffff_ffff;
    machine.regs.x[2] = SECOND;
    machine
}

fn step(machine: &mut Machine, word: u32) -> Exit {
    machine.run(word).unwrap()
}

fn apply(machine: &mut Machine, word: u32, operands: [u128; 4]) -> u128 {
    for (index, operand) in operands.into_iter().enumerate() {
        machine.set_vector(index, operand);
    }
    assert_eq!(step(machine, word), Exit::Next, "{word:08x}");
    machine.vector(0)
}

fn two(word: u32, destination: u128, source: u128) -> u128 {
    apply(&mut machine(), word, [destination, source, 0, 0])
}

fn three(word: u32, destination: u128, first: u128, second: u128) -> u128 {
    apply(&mut machine(), word, [destination, first, second, 0])
}

fn four(word: u32, first: u128, second: u128, third: u128) -> u128 {
    apply(&mut machine(), word, [0, first, second, third])
}

fn block_value(text: &str) -> u128 {
    let bytes: Vec<u8> =
        (0..16).map(|index| u8::from_str_radix(&text[2 * index..2 * index + 2], 16).unwrap()).collect();
    u128::from_le_bytes(bytes.try_into().unwrap())
}

fn assert_illegal(machine: &mut Machine, word: u32) {
    assert_eq!(step(machine, word), Exit::Trap, "{word:08x}");
    assert_eq!(machine.hart.trap_kind(), Some(TrapKind::Illegal), "{word:08x}");
    assert_eq!(machine.hart.trap_value, u64::from(word), "{word:08x}");
}

#[test]
fn every_instruction_runs_with_its_feature_and_traps_without_it() {
    for (word, feature) in GATED {
        let mut enabled = machine();
        assert_eq!(step(&mut enabled, word), Exit::Next, "{word:08x}");
        let mut disabled = machine();
        disabled.private.isa = kwemu_state::isa::IMPLEMENTED & !feature.bit();
        assert_illegal(&mut disabled, word);
        assert_eq!(disabled.vector(0), SEED, "{word:08x}");
        assert_eq!(disabled.regs.x[2], SECOND);
        assert_eq!(disabled.regs.pc, START);
    }
}

#[test]
fn an_instruction_of_another_feature_does_not_enable_it() {
    for (word, feature) in GATED {
        let mut only_others = machine();
        only_others.private.isa = kwemu_state::isa::IMPLEMENTED & !feature.bit();
        assert_illegal(&mut only_others, word);
        let mut only_this = machine();
        only_this.private.isa = feature.bit();
        assert_eq!(step(&mut only_this, word), Exit::Next, "{word:08x}");
    }
}

#[test]
fn reserved_encodings_trap_with_the_raw_word() {
    for word in RESERVED {
        let mut machine = machine();
        assert_illegal(&mut machine, word);
        assert_eq!(machine.vector(0), SEED);
    }
}

#[test]
fn sha1h_writes_a_scalar_and_clears_the_rest_of_the_register() {
    let mut machine = machine();
    assert_eq!(step(&mut machine, SHA1H), Exit::Next);
    assert_eq!(machine.vector(0), u128::from(0x7654_3211_u32.rotate_left(30)));
}

#[test]
fn full_register_results_overwrite_all_128_bits() {
    let mut machine = machine();
    machine.set_vector(0, u128::MAX);
    assert_eq!(step(&mut machine, AESMC), Exit::Next);
    assert_eq!(machine.vector(0), kwemu_exec::shared::aes::mix_columns(SEED + 1));
}

#[test]
fn aes_round_one_of_fips_197_c1() {
    let state = block_value("00112233445566778899aabbccddeeff");
    let key = block_value("000102030405060708090a0b0c0d0e0f");
    let substituted = two(AESE, state, key);
    assert_eq!(substituted, block_value("6353e08c0960e104cd70b751bacad0e7"));
    let mixed = block_value("5f72641557f5bc92f7be3b291db9f91a");
    assert_eq!(two(AESMC, 0, substituted), mixed);
    assert_eq!(two(AESIMC, 0, mixed), substituted);
    assert_eq!(two(AESD, substituted, 0), state ^ key);
}

fn key_schedule_128(text: &str) -> [u128; 11] {
    const ROTATE_WORD: u32 = 8;
    const REDUCTION: u8 = 0x1b;
    const HIGH_BIT: u8 = 0x80;
    let mut schedule = [0_u128; 11];
    schedule[0] = block_value(text);
    let mut round_constant = 1_u8;
    for round in 1..schedule.len() {
        let previous = words(schedule[round - 1]);
        let rotated = from_words([previous[3].rotate_right(ROTATE_WORD); 4]);
        let substituted = words(two(AESE, rotated, 0))[0] ^ u32::from(round_constant);
        let mut next = [previous[0] ^ substituted, 0, 0, 0];
        for index in 1..4 {
            next[index] = previous[index] ^ next[index - 1];
        }
        schedule[round] = from_words(next);
        let doubled = round_constant << 1;
        round_constant = if round_constant & HIGH_BIT != 0 { doubled ^ REDUCTION } else { doubled };
    }
    schedule
}

#[test]
fn aes_128_encryption_and_decryption_through_the_instructions() {
    let plaintext = block_value("00112233445566778899aabbccddeeff");
    let ciphertext = block_value("69c4e0d86a7b0430d8cdb78070b4c55a");
    let keys = key_schedule_128("000102030405060708090a0b0c0d0e0f");
    let mut state = plaintext;
    for key in &keys[..9] {
        state = two(AESMC, 0, two(AESE, state, *key));
    }
    assert_eq!(two(AESE, state, keys[9]) ^ keys[10], ciphertext);
    let mut state = two(AESIMC, 0, two(AESD, ciphertext, keys[10]));
    for round in (2..=9).rev() {
        state = two(AESIMC, 0, two(AESD, state, two(AESIMC, 0, keys[round])));
    }
    assert_eq!(two(AESD, state, two(AESIMC, 0, keys[1])) ^ keys[0], plaintext);
}

fn big_endian_words(block: &[u8], quad: usize) -> u128 {
    let mut lanes = [0_u32; 4];
    for (lane, word) in lanes.iter_mut().enumerate() {
        let at = 16 * quad + 4 * lane;
        *word = u32::from_be_bytes(block[at..at + 4].try_into().unwrap());
    }
    from_words(lanes)
}

fn padded(message: &[u8], block_length: usize, length_bytes: usize) -> Vec<u8> {
    let blocks = (message.len() + 1 + length_bytes).div_ceil(block_length);
    let mut out = vec![0_u8; blocks * block_length];
    out[..message.len()].copy_from_slice(message);
    out[message.len()] = 0x80;
    let end = out.len();
    out[end - 8..].copy_from_slice(&(message.len() as u64 * 8).to_be_bytes());
    out
}

fn add_lanes(quad: u128, constants: [u32; 4]) -> u128 {
    let mut lanes = words(quad);
    for (lane, constant) in lanes.iter_mut().zip(constants) {
        *lane = lane.wrapping_add(constant);
    }
    from_words(lanes)
}

const SHA1_INITIAL: [u32; 5] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476, 0xc3d2_e1f0];
const SHA1_CONSTANTS: [u32; 4] = [0x5a82_7999, 0x6ed9_eba1, 0x8f1b_bcdc, 0xca62_c1d6];

fn sha1_compress(state: &mut [u32; 5], block: &[u8]) {
    let mut w = [0_u128; 4];
    for (quad, slot) in w.iter_mut().enumerate() {
        *slot = big_endian_words(block, quad);
    }
    let mut abcd = from_words([state[0], state[1], state[2], state[3]]);
    let mut e = u128::from(state[4]);
    for quad in 0..20 {
        let wk = add_lanes(w[quad % 4], [SHA1_CONSTANTS[quad / 5]; 4]);
        let next_e = two(SHA1H, 0, abcd);
        let function = match quad / 5 {
            0 => SHA1C,
            2 => SHA1M,
            _ => SHA1P,
        };
        abcd = three(function, abcd, e, wk);
        e = next_e;
        if quad < 16 {
            let first = three(SHA1SU0, w[quad % 4], w[(quad + 1) % 4], w[(quad + 2) % 4]);
            w[quad % 4] = two(SHA1SU1, first, w[(quad + 3) % 4]);
        }
    }
    let sum = words(abcd);
    for index in 0..4 {
        state[index] = state[index].wrapping_add(sum[index]);
    }
    state[4] = state[4].wrapping_add(words(e)[0]);
}

fn sha1_digest(message: &[u8]) -> [u32; 5] {
    let mut state = SHA1_INITIAL;
    for block in padded(message, 64, 8).chunks(64) {
        sha1_compress(&mut state, block);
    }
    state
}

#[test]
fn sha1_through_the_instructions() {
    assert_eq!(sha1_digest(b"abc"), [0xa999_3e36, 0x4706_816a, 0xba3e_2571, 0x7850_c26c, 0x9cd0_d89d]);
    assert_eq!(sha1_digest(b""), [0xda39_a3ee, 0x5e6b_4b0d, 0x3255_bfef, 0x9560_1890, 0xafd8_0709]);
    assert_eq!(
        sha1_digest(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        [0x8498_3e44, 0x1c3b_d26e, 0xbaae_4aa1, 0xf951_29e5, 0xe546_70f1]
    );
}

const SHA256_INITIAL: [u32; 8] =
    [0x6a09_e667, 0xbb67_ae85, 0x3c6e_f372, 0xa54f_f53a, 0x510e_527f, 0x9b05_688c, 0x1f83_d9ab, 0x5be0_cd19];
const SHA256_K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

fn sha256_compress(state: &mut [u32; 8], block: &[u8]) {
    let mut w = [0_u128; 4];
    for (quad, slot) in w.iter_mut().enumerate() {
        *slot = big_endian_words(block, quad);
    }
    let mut abcd = from_words([state[0], state[1], state[2], state[3]]);
    let mut efgh = from_words([state[4], state[5], state[6], state[7]]);
    let (abcd0, efgh0) = (abcd, efgh);
    for quad in 0..16 {
        let constants =
            [SHA256_K[4 * quad], SHA256_K[4 * quad + 1], SHA256_K[4 * quad + 2], SHA256_K[4 * quad + 3]];
        let wk = add_lanes(w[quad % 4], constants);
        let previous = abcd;
        abcd = three(SHA256H, abcd, efgh, wk);
        efgh = three(SHA256H2, efgh, previous, wk);
        if quad < 12 {
            let first = two(SHA256SU0, w[quad % 4], w[(quad + 1) % 4]);
            w[quad % 4] = three(SHA256SU1, first, w[(quad + 2) % 4], w[(quad + 3) % 4]);
        }
    }
    let low = words(abcd);
    let high = words(efgh);
    let (low0, high0) = (words(abcd0), words(efgh0));
    for index in 0..4 {
        state[index] = low[index].wrapping_add(low0[index]);
        state[index + 4] = high[index].wrapping_add(high0[index]);
    }
}

fn sha256_digest(message: &[u8]) -> [u32; 8] {
    let mut state = SHA256_INITIAL;
    for block in padded(message, 64, 8).chunks(64) {
        sha256_compress(&mut state, block);
    }
    state
}

#[test]
fn sha256_through_the_instructions() {
    assert_eq!(
        sha256_digest(b"abc"),
        [
            0xba78_16bf,
            0x8f01_cfea,
            0x4141_40de,
            0x5dae_2223,
            0xb003_61a3,
            0x9617_7a9c,
            0xb410_ff61,
            0xf200_15ad
        ]
    );
    assert_eq!(
        sha256_digest(b""),
        [
            0xe3b0_c442,
            0x98fc_1c14,
            0x9afb_f4c8,
            0x996f_b924,
            0x27ae_41e4,
            0x649b_934c,
            0xa495_991b,
            0x7852_b855
        ]
    );
    assert_eq!(
        sha256_digest(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        [
            0x248d_6a61,
            0xd206_38b8,
            0xe5c0_2693,
            0x0c3e_6039,
            0xa33c_e459,
            0x64ff_2167,
            0xf6ec_edd4,
            0x19db_06c1
        ]
    );
}

const SHA512_K: [u64; 80] = [
    0x428a_2f98_d728_ae22,
    0x7137_4491_23ef_65cd,
    0xb5c0_fbcf_ec4d_3b2f,
    0xe9b5_dba5_8189_dbbc,
    0x3956_c25b_f348_b538,
    0x59f1_11f1_b605_d019,
    0x923f_82a4_af19_4f9b,
    0xab1c_5ed5_da6d_8118,
    0xd807_aa98_a303_0242,
    0x1283_5b01_4570_6fbe,
    0x2431_85be_4ee4_b28c,
    0x550c_7dc3_d5ff_b4e2,
    0x72be_5d74_f27b_896f,
    0x80de_b1fe_3b16_96b1,
    0x9bdc_06a7_25c7_1235,
    0xc19b_f174_cf69_2694,
    0xe49b_69c1_9ef1_4ad2,
    0xefbe_4786_384f_25e3,
    0x0fc1_9dc6_8b8c_d5b5,
    0x240c_a1cc_77ac_9c65,
    0x2de9_2c6f_592b_0275,
    0x4a74_84aa_6ea6_e483,
    0x5cb0_a9dc_bd41_fbd4,
    0x76f9_88da_8311_53b5,
    0x983e_5152_ee66_dfab,
    0xa831_c66d_2db4_3210,
    0xb003_27c8_98fb_213f,
    0xbf59_7fc7_beef_0ee4,
    0xc6e0_0bf3_3da8_8fc2,
    0xd5a7_9147_930a_a725,
    0x06ca_6351_e003_826f,
    0x1429_2967_0a0e_6e70,
    0x27b7_0a85_46d2_2ffc,
    0x2e1b_2138_5c26_c926,
    0x4d2c_6dfc_5ac4_2aed,
    0x5338_0d13_9d95_b3df,
    0x650a_7354_8baf_63de,
    0x766a_0abb_3c77_b2a8,
    0x81c2_c92e_47ed_aee6,
    0x9272_2c85_1482_353b,
    0xa2bf_e8a1_4cf1_0364,
    0xa81a_664b_bc42_3001,
    0xc24b_8b70_d0f8_9791,
    0xc76c_51a3_0654_be30,
    0xd192_e819_d6ef_5218,
    0xd699_0624_5565_a910,
    0xf40e_3585_5771_202a,
    0x106a_a070_32bb_d1b8,
    0x19a4_c116_b8d2_d0c8,
    0x1e37_6c08_5141_ab53,
    0x2748_774c_df8e_eb99,
    0x34b0_bcb5_e19b_48a8,
    0x391c_0cb3_c5c9_5a63,
    0x4ed8_aa4a_e341_8acb,
    0x5b9c_ca4f_7763_e373,
    0x682e_6ff3_d6b2_b8a3,
    0x748f_82ee_5def_b2fc,
    0x78a5_636f_4317_2f60,
    0x84c8_7814_a1f0_ab72,
    0x8cc7_0208_1a64_39ec,
    0x90be_fffa_2363_1e28,
    0xa450_6ceb_de82_bde9,
    0xbef9_a3f7_b2c6_7915,
    0xc671_78f2_e372_532b,
    0xca27_3ece_ea26_619c,
    0xd186_b8c7_21c0_c207,
    0xeada_7dd6_cde0_eb1e,
    0xf57d_4f7f_ee6e_d178,
    0x06f0_67aa_7217_6fba,
    0x0a63_7dc5_a2c8_98a6,
    0x113f_9804_bef9_0dae,
    0x1b71_0b35_131c_471b,
    0x28db_77f5_2304_7d84,
    0x32ca_ab7b_40c7_2493,
    0x3c9e_be0a_15c9_bebc,
    0x431d_67c4_9c10_0d4c,
    0x4cc5_d4be_cb3e_42b6,
    0x597f_299c_fc65_7e2a,
    0x5fcb_6fab_3ad6_faec,
    0x6c44_198c_4a47_5817,
];
const SHA512_INITIAL: [u64; 8] = [
    0x6a09_e667_f3bc_c908,
    0xbb67_ae85_84ca_a73b,
    0x3c6e_f372_fe94_f82b,
    0xa54f_f53a_5f1d_36f1,
    0x510e_527f_ade6_82d1,
    0x9b05_688c_2b3e_6c1f,
    0x1f83_d9ab_fb41_bd6b,
    0x5be0_cd19_137e_2179,
];

fn add_pairs(first: u128, second: u128) -> u128 {
    let [a0, a1] = halves(first);
    let [b0, b1] = halves(second);
    from_halves([a0.wrapping_add(b0), a1.wrapping_add(b1)])
}

fn extract(first: u128, second: u128) -> u128 {
    from_halves([halves(first)[1], halves(second)[0]])
}

fn sha512_compress(state: &mut [u64; 8], block: &[u8]) {
    let mut message = [0_u128; 8];
    for (index, quad) in message.iter_mut().enumerate() {
        let at = 16 * index;
        let low = u64::from_be_bytes(block[at..at + 8].try_into().unwrap());
        let high = u64::from_be_bytes(block[at + 8..at + 16].try_into().unwrap());
        *quad = from_halves([low, high]);
    }
    let mut h = [
        from_halves([state[0], state[1]]),
        from_halves([state[2], state[3]]),
        from_halves([state[4], state[5]]),
        from_halves([state[6], state[7]]),
        0,
    ];
    let saved = h;
    let mut roles = [0_usize, 1, 2, 3, 4];
    for step in 0..40 {
        let m0 = step % 8;
        let words0 = halves(message[m0]);
        let kw = from_halves([
            SHA512_K[2 * step + 1].wrapping_add(words0[1]),
            SHA512_K[2 * step].wrapping_add(words0[0]),
        ]);
        let (h1, h2, h3) = (h[roles[1]], h[roles[2]], h[roles[3]]);
        let (v5, v6) = (extract(h2, h3), extract(h1, h2));
        let mut t3 = add_pairs(h3, kw);
        if step < 32 {
            message[m0] = two(SHA512SU0, message[m0], message[(step + 1) % 8]);
        }
        let v7 = extract(message[(step + 4) % 8], message[(step + 5) % 8]);
        t3 = three(SHA512H, t3, v5, v6);
        if step < 32 {
            message[m0] = three(SHA512SU1, message[m0], message[(step + 7) % 8], v7);
        }
        h[roles[4]] = add_pairs(h1, t3);
        h[roles[3]] = three(SHA512H2, t3, h1, h[roles[0]]);
        roles = [roles[3], roles[0], roles[4], roles[2], roles[1]];
    }
    for index in 0..4 {
        let sum = halves(add_pairs(h[roles[index]], saved[index]));
        state[2 * index] = sum[0];
        state[2 * index + 1] = sum[1];
    }
}

fn sha512_digest(message: &[u8]) -> [u64; 8] {
    let mut state = SHA512_INITIAL;
    for block in padded(message, 128, 16).chunks(128) {
        sha512_compress(&mut state, block);
    }
    state
}

#[test]
fn sha512_through_the_instructions() {
    assert_eq!(
        sha512_digest(b"abc"),
        [
            0xddaf_35a1_9361_7aba,
            0xcc41_7349_ae20_4131,
            0x12e6_fa4e_89a9_7ea2,
            0x0a9e_eee6_4b55_d39a,
            0x2192_992a_274f_c1a8,
            0x36ba_3c23_a3fe_ebbd,
            0x454d_4423_643c_e80e,
            0x2a9a_c94f_a54c_a49f,
        ]
    );
    let long = b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu";
    assert_eq!(
        sha512_digest(long),
        [
            0x8e95_9b75_dae3_13da,
            0x8cf4_f728_14fc_143f,
            0x8f77_79c6_eb9f_7fa1,
            0x7299_aead_b688_9018,
            0x501d_289e_4900_f7e4,
            0x331b_99de_c4b5_433a,
            0xc7d3_29ee_b6dd_2654,
            0x5e96_e55b_874b_e909,
        ]
    );
    assert_eq!(
        sha512_digest(b""),
        [
            0xcf83_e135_7eef_b8bd,
            0xf154_2850_d66d_8007,
            0xd620_e405_0b57_15dc,
            0x83f4_a921_d36c_e9ce,
            0x47d0_d13c_5d85_f2b0,
            0xff83_18d2_877e_ec2f,
            0x63b9_31bd_4741_7a81,
            0xa538_327a_f927_da3e,
        ]
    );
}

const KECCAK_ROTATIONS: [u32; 25] =
    [0, 1, 62, 28, 27, 36, 44, 6, 55, 20, 3, 10, 43, 25, 39, 41, 45, 15, 21, 8, 18, 2, 61, 56, 14];
const KECCAK_CONSTANTS: [u64; 24] = [
    0x0000_0000_0000_0001,
    0x0000_0000_0000_8082,
    0x8000_0000_0000_808a,
    0x8000_0000_8000_8000,
    0x0000_0000_0000_808b,
    0x0000_0000_8000_0001,
    0x8000_0000_8000_8081,
    0x8000_0000_0000_8009,
    0x0000_0000_0000_008a,
    0x0000_0000_0000_0088,
    0x0000_0000_8000_8009,
    0x0000_0000_8000_000a,
    0x0000_0000_8000_808b,
    0x8000_0000_0000_008b,
    0x8000_0000_0000_8089,
    0x8000_0000_0000_8003,
    0x8000_0000_0000_8002,
    0x8000_0000_0000_0080,
    0x0000_0000_0000_800a,
    0x8000_0000_8000_000a,
    0x8000_0000_8000_8081,
    0x8000_0000_0000_8080,
    0x0000_0000_8000_0001,
    0x8000_0000_8000_8008,
];

fn xar_by(rotation: u32, first: u128, second: u128) -> u128 {
    let word = XAR_7 & !(0x3f << 10) | (rotation << 10);
    three(word, 0, first, second)
}

fn keccak_f(a: &mut [u128; 25]) {
    for constant in KECCAK_CONSTANTS {
        let mut columns = [0_u128; 5];
        for x in 0..5 {
            columns[x] = four(EOR3, four(EOR3, a[x], a[x + 5], a[x + 10]), a[x + 15], a[x + 20]);
        }
        let mut d = [0_u128; 5];
        for x in 0..5 {
            d[x] = three(RAX1, 0, columns[(x + 4) % 5], columns[(x + 1) % 5]);
        }
        let mut b = [0_u128; 25];
        for x in 0..5 {
            for y in 0..5 {
                b[y + 5 * ((2 * x + 3 * y) % 5)] =
                    xar_by((64 - KECCAK_ROTATIONS[x + 5 * y]) % 64, a[x + 5 * y], d[x]);
            }
        }
        for y in 0..5 {
            for x in 0..5 {
                a[x + 5 * y] = four(BCAX, b[x + 5 * y], b[(x + 2) % 5 + 5 * y], b[(x + 1) % 5 + 5 * y]);
            }
        }
        a[0] ^= from_halves([constant, constant]);
    }
}

fn sponge(output: usize, rate: usize, padding: u8, messages: [&[u8]; 2]) -> [Vec<u8>; 2] {
    let mut a = [0_u128; 25];
    let mut blocks = [[0_u8; 200]; 2];
    for (lane, message) in messages.into_iter().enumerate() {
        blocks[lane][..message.len()].copy_from_slice(message);
        blocks[lane][message.len()] ^= padding;
        blocks[lane][rate - 1] ^= 0x80;
    }
    for index in 0..rate / 8 {
        let low = u64::from_le_bytes(blocks[0][8 * index..8 * index + 8].try_into().unwrap());
        let high = u64::from_le_bytes(blocks[1][8 * index..8 * index + 8].try_into().unwrap());
        a[index] = from_halves([low, high]);
    }
    keccak_f(&mut a);
    let mut out = [Vec::new(), Vec::new()];
    for quad in a.iter().take(output / 8) {
        let lanes = halves(*quad);
        for lane in 0..2 {
            out[lane].extend_from_slice(&lanes[lane].to_le_bytes());
        }
    }
    out
}

fn hex(bytes: &[u8]) -> String {
    let mut text = String::new();
    for byte in bytes {
        write!(text, "{byte:02x}").unwrap();
    }
    text
}

#[test]
fn sha3_256_and_shake128_through_the_instructions() {
    let digests = sponge(32, 136, 0x06, [b"", b"abc"]);
    assert_eq!(hex(&digests[0]), "a7ffc6f8bf1ed76651c14756a061d662f580ff4de43b49fa82d80a4b80f8434a");
    assert_eq!(hex(&digests[1]), "3a985da74fe225b2045c172d6bd390bd855f086e3e9d525b46bfe24511431532");
    let shake = sponge(32, 168, 0x1f, [b"", b""]);
    assert_eq!(hex(&shake[0]), "7f9c2ba4e88f827d616045507605853ed73b8093f6efbc88eb1a6eacfa66ef26");
}

#[test]
fn sha3_instructions_at_their_edges() {
    let high_bits = from_halves([1 << 63, 0xc000_0000_0000_0000]);
    assert_eq!(three(RAX1, 0, 0, high_bits), from_halves([1, 0x8000_0000_0000_0001]));
    assert_eq!(xar_by(0, from_halves([1, 4]), from_halves([2, 1])), from_halves([3, 5]));
    assert_eq!(
        xar_by(1, from_halves([3, 0]), from_halves([0, 1])),
        from_halves([0x8000_0000_0000_0001, 1 << 63])
    );
    assert_eq!(four(BCAX, 0xff, 0x0f, 0xf0), 0xf0);
    assert_eq!(four(BCAX, 0, 0xff, 0x0f), 0xf0);
    assert_eq!(four(EOR3, 1, 2, 4), 7);
}

#[test]
fn registers_may_alias_between_destination_and_sources() {
    let mut machine = machine();
    let value = machine.vector(1);
    let aese_v1_v1 = AESE | (1 << 5) | 1;
    assert_eq!(step(&mut machine, aese_v1_v1), Exit::Next);
    assert_eq!(machine.vector(1), kwemu_exec::shared::aes::aese(value, value));
}
