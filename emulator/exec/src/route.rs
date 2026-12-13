use kwemu_state::field::Field;

const OP0: Field = Field::new(28, 25);
const TOP: Field = Field::new(31, 28);
const SIMD_STRUCTURE_MASK: u32 = 0xbe00_0000;
const SIMD_STRUCTURE_VALUE: u32 = 0x0c00_0000;
const CRYPTO_AES_MASK: u32 = 0xff3e_0c00;
const CRYPTO_AES_VALUE: u32 = 0x4e28_0800;
const CRYPTO_SHA_THREE_MASK: u32 = 0xff20_8c00;
const CRYPTO_SHA_THREE_VALUE: u32 = 0x5e00_0000;
const CRYPTO_SHA_TWO_MASK: u32 = 0xff3e_0c00;
const CRYPTO_SHA_TWO_VALUE: u32 = 0x5e28_0800;
const SCALAR_COPY_MASK: u32 = 0xdfe0_8400;
const SCALAR_COPY_VALUE: u32 = 0x5e00_0400;
const VECTOR_COPY_MASK: u32 = 0x9fe0_8400;
const VECTOR_COPY_VALUE: u32 = 0x0e00_0400;
const TABLE_MASK: u32 = 0xbf20_8c00;
const TABLE_VALUE: u32 = 0x0e00_0000;
const PERMUTE_VALUE: u32 = 0x0e00_0800;
const EXTRACT_MASK: u32 = 0xbf20_8400;
const EXTRACT_VALUE: u32 = 0x2e00_0000;
const MODIFIED_IMMEDIATE_MASK: u32 = 0x9ff8_0400;
const MODIFIED_IMMEDIATE_VALUE: u32 = 0x0f00_0400;
const LOGICAL_MASK: u32 = 0x9f20_fc00;
const LOGICAL_VALUE: u32 = 0x0e20_1c00;
const TOP_SCALAR_FP_MASK: u32 = 0b0101;
const TOP_SCALAR_FP_VALUE: u32 = 0b0001;
const TOP_CRYPTO: u32 = 0b1100;
const TOP_UNALLOCATED_BIT: u32 = 0b1000;
const TOP_SCALAR_SIMD_BIT: u32 = 1;
const OP0_UNALLOCATED_LOW: u32 = 0b0000;
const OP0_UNALLOCATED_HIGH: u32 = 0b0011;
const OP0_DP_IMM_A: u32 = 0b1000;
const OP0_DP_IMM_B: u32 = 0b1001;
const OP0_BRANCH_A: u32 = 0b1010;
const OP0_BRANCH_B: u32 = 0b1011;
const OP0_LDST_A: u32 = 0b0100;
const OP0_LDST_B: u32 = 0b0110;
const OP0_LDST_C: u32 = 0b1100;
const OP0_LDST_D: u32 = 0b1110;
const OP0_DP_REG_A: u32 = 0b0101;
const OP0_DP_REG_B: u32 = 0b1101;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Unallocated,
    DpImm,
    Branch,
    Ldst,
    SimdLdst,
    DpReg,
    Fp,
    SimdMove,
    SimdArith,
    Crypto,
}

impl Group {
    pub const ALL: [Self; GROUP_COUNT] = [
        Self::Unallocated,
        Self::DpImm,
        Self::Branch,
        Self::Ldst,
        Self::SimdLdst,
        Self::DpReg,
        Self::Fp,
        Self::SimdMove,
        Self::SimdArith,
        Self::Crypto,
    ];
}

pub const GROUP_COUNT: usize = 10;

impl Group {
    #[must_use]
    pub const fn from_raw(raw: u32) -> Option<Self> {
        let mut index = 0;
        while index < GROUP_COUNT {
            if Self::ALL[index] as u32 == raw {
                return Some(Self::ALL[index]);
            }
            index = index.wrapping_add(1);
        }
        None
    }
}

#[must_use]
pub const fn route(word: u32) -> Group {
    let op0 = OP0.get(word);
    match op0 {
        OP0_UNALLOCATED_LOW..=OP0_UNALLOCATED_HIGH => Group::Unallocated,
        OP0_DP_IMM_A | OP0_DP_IMM_B => Group::DpImm,
        OP0_BRANCH_A | OP0_BRANCH_B => Group::Branch,
        OP0_LDST_A | OP0_LDST_B | OP0_LDST_C | OP0_LDST_D => route_load_store(word),
        OP0_DP_REG_A | OP0_DP_REG_B => Group::DpReg,
        _ => route_simd_fp(word),
    }
}

const fn route_load_store(word: u32) -> Group {
    if word & SIMD_STRUCTURE_MASK == SIMD_STRUCTURE_VALUE { Group::SimdLdst } else { Group::Ldst }
}

const fn is_crypto(word: u32) -> bool {
    word & CRYPTO_AES_MASK == CRYPTO_AES_VALUE
        || word & CRYPTO_SHA_THREE_MASK == CRYPTO_SHA_THREE_VALUE
        || word & CRYPTO_SHA_TWO_MASK == CRYPTO_SHA_TWO_VALUE
}

const fn is_vector_move(word: u32) -> bool {
    word & VECTOR_COPY_MASK == VECTOR_COPY_VALUE
        || word & TABLE_MASK == TABLE_VALUE
        || word & TABLE_MASK == PERMUTE_VALUE
        || word & EXTRACT_MASK == EXTRACT_VALUE
        || word & MODIFIED_IMMEDIATE_MASK == MODIFIED_IMMEDIATE_VALUE
        || word & LOGICAL_MASK == LOGICAL_VALUE
}

const fn route_simd_fp(word: u32) -> Group {
    let top = TOP.get(word);
    if top & TOP_SCALAR_FP_MASK == TOP_SCALAR_FP_VALUE {
        return Group::Fp;
    }
    if top == TOP_CRYPTO {
        return Group::Crypto;
    }
    if top & TOP_UNALLOCATED_BIT != 0 {
        return Group::Unallocated;
    }
    if is_crypto(word) {
        return Group::Crypto;
    }
    if top & TOP_SCALAR_SIMD_BIT != 0 {
        return if word & SCALAR_COPY_MASK == SCALAR_COPY_VALUE { Group::SimdMove } else { Group::SimdArith };
    }
    if is_vector_move(word) { Group::SimdMove } else { Group::SimdArith }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_known_words_to_their_group() {
        let cases = [
            (0x9100_0420, Group::DpImm),
            (0x9000_0001, Group::DpImm),
            (0xd400_0001, Group::Branch),
            (0x1400_0000, Group::Branch),
            (0xf940_0020, Group::Ldst),
            (0x4c40_7000, Group::SimdLdst),
            (0x8b02_0020, Group::DpReg),
            (0x9ac2_0820, Group::DpReg),
            (0x1e22_2820, Group::Fp),
            (0x4e08_3c00, Group::SimdMove),
            (0x4ea0_8420, Group::SimdArith),
            (0x4e28_4820, Group::Crypto),
            (0xce00_0000, Group::Crypto),
            (0x0000_0000, Group::Unallocated),
            (0x0400_0000, Group::Unallocated),
        ];
        for (word, group) in cases {
            assert_eq!(route(word), group, "{word:08x}");
        }
    }
}
