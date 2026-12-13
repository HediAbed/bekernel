use super::quad_lanes::{from_halves, from_words, halves, words};

const STATE_BYTES: usize = 16;
const COLUMN_LENGTH: usize = 4;
const ROW_SHIFT_FORWARD: usize = 1;
const ROW_SHIFT_INVERSE: usize = 3;
const BYTE_BITS: u32 = 8;
const HALF_BYTE_ROTATE: u32 = 16;
const THREE_BYTE_ROTATE: u32 = 24;
const HIGH_BITS: u32 = 0x0101_0101;
const LOW_SEVEN_BITS: u32 = 0x7f7f_7f7f;
const REDUCTION: u32 = 0x1b;
const XTIME_SHIFT: u32 = 7;
const PLANE_COUNT: usize = PLANES as usize;
const PRODUCT_COUNT: usize = 18;
const PLANES: u32 = 8;
const HALF_PLANE_BITS: u32 = 8;
const SWAP_ONE_MASK: u64 = 0x00aa_00aa_00aa_00aa;
const SWAP_ONE_SHIFT: u32 = 7;
const SWAP_TWO_MASK: u64 = 0x0000_cccc_0000_cccc;
const SWAP_TWO_SHIFT: u32 = 14;
const SWAP_FOUR_MASK: u64 = 0x0000_0000_f0f0_f0f0;
const SWAP_FOUR_SHIFT: u32 = 28;
const LOW_BYTE_MASK: u16 = 0xff;

type Planes = [u16; PLANE_COUNT];
type Shuffle = [usize; STATE_BYTES];

const fn row_shift(direction: usize) -> Shuffle {
    let mut map = [0_usize; STATE_BYTES];
    let mut index = 0;
    while index < STATE_BYTES {
        let row = index % COLUMN_LENGTH;
        let column = index / COLUMN_LENGTH;
        let source_column = column.wrapping_add(direction.wrapping_mul(row)) % COLUMN_LENGTH;
        map[index] = row.wrapping_add(COLUMN_LENGTH.wrapping_mul(source_column));
        index = index.wrapping_add(1);
    }
    map
}

const SHIFT_ROWS: Shuffle = row_shift(ROW_SHIFT_FORWARD);
const INVERSE_SHIFT_ROWS: Shuffle = row_shift(ROW_SHIFT_INVERSE);

fn shuffle(value: u128, map: &Shuffle) -> u128 {
    let bytes = value.to_le_bytes();
    let mut out = [0_u8; STATE_BYTES];
    let mut index = 0;
    while index < STATE_BYTES {
        out[index] = bytes[map[index]];
        index = index.wrapping_add(1);
    }
    u128::from_le_bytes(out)
}

fn xtime(column: u32) -> u32 {
    let high = column.wrapping_shr(XTIME_SHIFT) & HIGH_BITS;
    ((column & LOW_SEVEN_BITS).wrapping_shl(1)) ^ high.wrapping_mul(REDUCTION)
}

fn mix_column(column: u32) -> u32 {
    let next = column.rotate_right(BYTE_BITS);
    xtime(column ^ next)
        ^ next
        ^ column.rotate_right(HALF_BYTE_ROTATE)
        ^ column.rotate_right(THREE_BYTE_ROTATE)
}

fn inverse_mix_column(column: u32) -> u32 {
    let doubled = xtime(xtime(column ^ column.rotate_right(HALF_BYTE_ROTATE)));
    mix_column(column ^ doubled)
}

fn map_columns(value: u128, column: fn(u32) -> u32) -> u128 {
    let [first, second, third, fourth] = words(value);
    from_words([column(first), column(second), column(third), column(fourth)])
}

#[must_use]
pub fn mix_columns(value: u128) -> u128 {
    map_columns(value, mix_column)
}

#[must_use]
pub fn inverse_mix_columns(value: u128) -> u128 {
    map_columns(value, inverse_mix_column)
}

fn transpose8(value: u64) -> u64 {
    let mut x = value;
    let mut t = (x ^ x.wrapping_shr(SWAP_ONE_SHIFT)) & SWAP_ONE_MASK;
    x ^= t ^ t.wrapping_shl(SWAP_ONE_SHIFT);
    t = (x ^ x.wrapping_shr(SWAP_TWO_SHIFT)) & SWAP_TWO_MASK;
    x ^= t ^ t.wrapping_shl(SWAP_TWO_SHIFT);
    t = (x ^ x.wrapping_shr(SWAP_FOUR_SHIFT)) & SWAP_FOUR_MASK;
    x ^ t ^ t.wrapping_shl(SWAP_FOUR_SHIFT)
}

fn narrow(value: u64) -> u16 {
    let [byte, ..] = value.to_le_bytes();
    u16::from(byte)
}

fn to_planes(value: u128) -> Planes {
    let [low_half, high_half] = halves(value);
    let low = transpose8(low_half);
    let high = transpose8(high_half);
    let mut planes = [0_u16; PLANE_COUNT];
    let mut bit = 0_u32;
    while bit < PLANES {
        let shift = BYTE_BITS.wrapping_mul(bit);
        planes[bit as usize] =
            narrow(low.wrapping_shr(shift)) | narrow(high.wrapping_shr(shift)).wrapping_shl(HALF_PLANE_BITS);
        bit = bit.wrapping_add(1);
    }
    planes
}

fn from_planes(planes: Planes) -> u128 {
    let mut low = 0_u64;
    let mut high = 0_u64;
    let mut bit = 0_u32;
    while bit < PLANES {
        let shift = BYTE_BITS.wrapping_mul(bit);
        let plane = planes[bit as usize];
        low |= u64::from(plane & LOW_BYTE_MASK).wrapping_shl(shift);
        high |= u64::from(plane.wrapping_shr(HALF_PLANE_BITS)).wrapping_shl(shift);
        bit = bit.wrapping_add(1);
    }
    from_halves([transpose8(low), transpose8(high)])
}

fn inverse_affine(planes: Planes) -> Planes {
    let [p0, p1, p2, p3, p4, p5, p6, p7] = planes;
    [!(p7 ^ p5 ^ p2), p0 ^ p6 ^ p3, !(p1 ^ p7 ^ p4), p2 ^ p0 ^ p5, p3 ^ p1 ^ p6, p4 ^ p2 ^ p7, p5 ^ p3 ^ p0, p6 ^ p4 ^ p1]
}

struct Inputs {
    x7: u16,
    y1: u16,
    y2: u16,
    y3: u16,
    y4: u16,
    y5: u16,
    y6: u16,
    y7: u16,
    y8: u16,
    y9: u16,
    y10: u16,
    y11: u16,
    y12: u16,
    y13: u16,
    y14: u16,
    y15: u16,
    y16: u16,
    y17: u16,
    y18: u16,
    y19: u16,
    y20: u16,
    y21: u16,
}

struct Inverse {
    t29: u16,
    t33: u16,
    t37: u16,
    t40: u16,
    t41: u16,
    t42: u16,
    t43: u16,
    t44: u16,
    t45: u16,
}

fn top_linear(planes: Planes) -> Inputs {
    let [x7, x6, x5, x4, x3, x2, x1, x0] = planes;
    let y14 = x3 ^ x5;
    let y13 = x0 ^ x6;
    let y9 = x0 ^ x3;
    let y8 = x0 ^ x5;
    let t0 = x1 ^ x2;
    let y1 = t0 ^ x7;
    let y4 = y1 ^ x3;
    let y12 = y13 ^ y14;
    let y2 = y1 ^ x0;
    let y5 = y1 ^ x6;
    let y3 = y5 ^ y8;
    let t1 = x4 ^ y12;
    let y15 = t1 ^ x5;
    let y20 = t1 ^ x1;
    let y6 = y15 ^ x7;
    let y10 = y15 ^ t0;
    let y11 = y20 ^ y9;
    let y7 = x7 ^ y11;
    let y17 = y10 ^ y11;
    let y19 = y10 ^ y8;
    let y16 = t0 ^ y11;
    let y21 = y13 ^ y16;
    let y18 = x0 ^ y16;
    Inputs {
        x7, y1, y2, y3, y4, y5, y6, y7, y8, y9, y10, y11, y12, y13, y14, y15, y16, y17, y18, y19, y20, y21,
    }
}

fn inversion(input: &Inputs) -> Inverse {
    let t2 = input.y12 & input.y15;
    let t3 = input.y3 & input.y6;
    let t4 = t3 ^ t2;
    let t5 = input.y4 & input.x7;
    let t6 = t5 ^ t2;
    let t7 = input.y13 & input.y16;
    let t8 = input.y5 & input.y1;
    let t9 = t8 ^ t7;
    let t10 = input.y2 & input.y7;
    let t11 = t10 ^ t7;
    let t12 = input.y9 & input.y11;
    let t13 = input.y14 & input.y17;
    let t14 = t13 ^ t12;
    let t15 = input.y8 & input.y10;
    let t16 = t15 ^ t12;
    let t17 = t4 ^ t14;
    let t18 = t6 ^ t16;
    let t19 = t9 ^ t14;
    let t20 = t11 ^ t16;
    let t21 = t17 ^ input.y20;
    let t22 = t18 ^ input.y19;
    let t23 = t19 ^ input.y21;
    let t24 = t20 ^ input.y18;

    let t25 = t21 ^ t22;
    let t26 = t21 & t23;
    let t27 = t24 ^ t26;
    let t28 = t25 & t27;
    let t29 = t28 ^ t22;
    let t30 = t23 ^ t24;
    let t31 = t22 ^ t26;
    let t32 = t31 & t30;
    let t33 = t32 ^ t24;
    let t34 = t23 ^ t33;
    let t35 = t27 ^ t33;
    let t36 = t24 & t35;
    let t37 = t36 ^ t34;
    let t38 = t27 ^ t36;
    let t39 = t29 & t38;
    let t40 = t25 ^ t39;

    let t41 = t40 ^ t37;
    let t42 = t29 ^ t33;
    let t43 = t29 ^ t40;
    let t44 = t33 ^ t37;
    let t45 = t42 ^ t41;
    Inverse { t29, t33, t37, t40, t41, t42, t43, t44, t45 }
}

fn products(input: &Inputs, inverse: &Inverse) -> [u16; PRODUCT_COUNT] {
    [
        inverse.t44 & input.y15,
        inverse.t37 & input.y6,
        inverse.t33 & input.x7,
        inverse.t43 & input.y16,
        inverse.t40 & input.y1,
        inverse.t29 & input.y7,
        inverse.t42 & input.y11,
        inverse.t45 & input.y17,
        inverse.t41 & input.y10,
        inverse.t44 & input.y12,
        inverse.t37 & input.y3,
        inverse.t33 & input.y4,
        inverse.t43 & input.y13,
        inverse.t40 & input.y5,
        inverse.t29 & input.y2,
        inverse.t42 & input.y9,
        inverse.t45 & input.y14,
        inverse.t41 & input.y8,
    ]
}

fn bottom_linear(products: [u16; PRODUCT_COUNT]) -> Planes {
    let [z0, z1, z2, z3, z4, z5, z6, z7, z8, z9, z10, z11, z12, z13, z14, z15, z16, z17] = products;
    let t46 = z15 ^ z16;
    let t47 = z10 ^ z11;
    let t48 = z5 ^ z13;
    let t49 = z9 ^ z10;
    let t50 = z2 ^ z12;
    let t51 = z2 ^ z5;
    let t52 = z7 ^ z8;
    let t53 = z0 ^ z3;
    let t54 = z6 ^ z7;
    let t55 = z16 ^ z17;
    let t56 = z12 ^ t48;
    let t57 = t50 ^ t53;
    let t58 = z4 ^ t46;
    let t59 = z3 ^ t54;
    let t60 = t46 ^ t57;
    let t61 = z14 ^ t57;
    let t62 = t52 ^ t58;
    let t63 = t49 ^ t58;
    let t64 = z4 ^ t59;
    let t65 = t61 ^ t62;
    let t66 = z1 ^ t63;
    let s0 = t59 ^ t63;
    let s6 = t56 ^ !t62;
    let s7 = t48 ^ !t60;
    let t67 = t64 ^ t65;
    let s3 = t53 ^ t66;
    let s4 = t51 ^ t66;
    let s5 = t47 ^ t65;
    let s1 = t64 ^ !s3;
    let s2 = t55 ^ !t67;
    [s7, s6, s5, s4, s3, s2, s1, s0]
}

fn sbox(planes: Planes) -> Planes {
    let input = top_linear(planes);
    let inverse = inversion(&input);
    bottom_linear(products(&input, &inverse))
}

#[must_use]
pub fn sub_bytes(value: u128) -> u128 {
    from_planes(sbox(to_planes(value)))
}

#[must_use]
pub fn inverse_sub_bytes(value: u128) -> u128 {
    from_planes(inverse_affine(sbox(inverse_affine(to_planes(value)))))
}

#[must_use]
pub fn aese(destination: u128, source: u128) -> u128 {
    sub_bytes(shuffle(destination ^ source, &SHIFT_ROWS))
}

#[must_use]
pub fn aesd(destination: u128, source: u128) -> u128 {
    inverse_sub_bytes(shuffle(destination ^ source, &INVERSE_SHIFT_ROWS))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    fn gf_mul(mut a: u8, mut b: u8) -> u8 {
        let mut product = 0;
        while b != 0 {
            if b & 1 != 0 {
                product ^= a;
            }
            let carry = a & 0x80;
            a <<= 1;
            if carry != 0 {
                a ^= 0x1b;
            }
            b >>= 1;
        }
        product
    }

    fn reference_sbox(x: u8) -> u8 {
        let mut inverse = 0;
        for candidate in 1..=255_u8 {
            if gf_mul(x, candidate) == 1 {
                inverse = candidate;
            }
        }
        inverse ^ inverse.rotate_left(1) ^ inverse.rotate_left(2) ^ inverse.rotate_left(3) ^ inverse.rotate_left(4) ^ 0x63
    }

    fn reference_inverse_sbox(y: u8) -> u8 {
        (0..=255_u8).find(|&x| reference_sbox(x) == y).unwrap()
    }

    fn bytes(value: u128) -> [u8; 16] {
        value.to_le_bytes()
    }

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len() / 2).map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap()).collect()
    }

    fn block(text: &str) -> u128 {
        let mut out = [0_u8; 16];
        out.copy_from_slice(&hex(text));
        u128::from_le_bytes(out)
    }

    fn round_keys(key: &[u8]) -> Vec<u128> {
        let nk = key.len() / 4;
        let rounds = nk + 6;
        let mut w: Vec<[u8; 4]> = key.chunks(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
        let mut rcon = 1_u8;
        for i in nk..4 * (rounds + 1) {
            let mut t = w[i - 1];
            if i % nk == 0 {
                t = [t[1], t[2], t[3], t[0]].map(reference_sbox);
                t[0] ^= rcon;
                rcon = gf_mul(rcon, 2);
            } else if nk > 6 && i % nk == 4 {
                t = t.map(reference_sbox);
            }
            let previous = w[i - nk];
            w.push([previous[0] ^ t[0], previous[1] ^ t[1], previous[2] ^ t[2], previous[3] ^ t[3]]);
        }
        (0..=rounds)
            .map(|round| {
                let mut out = [0_u8; 16];
                for column in 0..4 {
                    out[4 * column..4 * column + 4].copy_from_slice(&w[4 * round + column]);
                }
                u128::from_le_bytes(out)
            })
            .collect()
    }

    fn encrypt(keys: &[u128], plaintext: u128) -> u128 {
        let last = keys.len() - 1;
        let mut state = plaintext;
        for key in &keys[..last - 1] {
            state = mix_columns(aese(state, *key));
        }
        aese(state, keys[last - 1]) ^ keys[last]
    }

    fn decrypt(keys: &[u128], ciphertext: u128) -> u128 {
        let last = keys.len() - 1;
        let mut state = inverse_mix_columns(aesd(ciphertext, keys[last]));
        for round in (2..last).rev() {
            state = inverse_mix_columns(aesd(state, inverse_mix_columns(keys[round])));
        }
        aesd(state, inverse_mix_columns(keys[1])) ^ keys[0]
    }

    const PLAINTEXT: &str = "00112233445566778899aabbccddeeff";
    const BYTES_128: usize = 16;
    const BYTES_192: usize = 24;
    const BYTES_256: usize = 32;

    fn sequential_key(length: usize) -> Vec<u8> {
        (0..length).map(|index| u8::try_from(index).unwrap()).collect()
    }

    fn check_fips_197(key_length: usize, ciphertext: &str) {
        let keys = round_keys(&sequential_key(key_length));
        assert_eq!(encrypt(&keys, block(PLAINTEXT)), block(ciphertext));
        assert_eq!(decrypt(&keys, block(ciphertext)), block(PLAINTEXT));
    }

    #[test]
    fn fips_197_appendix_c_aes_128() {
        check_fips_197(BYTES_128, "69c4e0d86a7b0430d8cdb78070b4c55a");
    }

    #[test]
    fn fips_197_appendix_c_aes_192() {
        check_fips_197(BYTES_192, "dda97ca4864cdfe06eaf70a0ec0d7191");
    }

    #[test]
    fn fips_197_appendix_c_aes_256() {
        check_fips_197(BYTES_256, "8ea2b7ca516745bfeafc49904b496089");
    }

    #[test]
    fn fips_197_appendix_b_cipher_example() {
        let keys = round_keys(&hex("2b7e151628aed2a6abf7158809cf4f3c"));
        let ciphertext = encrypt(&keys, block("3243f6a8885a308d313198a2e0370734"));
        assert_eq!(ciphertext, block("3925841d02dc09fbdc118597196a0b32"));
    }

    #[test]
    fn substitution_matches_the_field_definition_for_every_byte() {
        for base in 0..16_u8 {
            let mut input = [0_u8; 16];
            for (offset, byte) in input.iter_mut().enumerate() {
                *byte = base * 16 + u8::try_from(offset).unwrap();
            }
            let forward = bytes(sub_bytes(u128::from_le_bytes(input)));
            let inverse = bytes(inverse_sub_bytes(u128::from_le_bytes(input)));
            for offset in 0..16 {
                assert_eq!(forward[offset], reference_sbox(input[offset]));
                assert_eq!(inverse[offset], reference_inverse_sbox(input[offset]));
            }
        }
    }

    #[test]
    fn mix_columns_known_columns() {
        let columns = [
            ([0xdb, 0x13, 0x53, 0x45], [0x8e, 0x4d, 0xa1, 0xbc]),
            ([0xf2, 0x0a, 0x22, 0x5c], [0x9f, 0xdc, 0x58, 0x9d]),
            ([0x01, 0x01, 0x01, 0x01], [0x01, 0x01, 0x01, 0x01]),
            ([0xc6, 0xc6, 0xc6, 0xc6], [0xc6, 0xc6, 0xc6, 0xc6]),
            ([0xd4, 0xd4, 0xd4, 0xd5], [0xd5, 0xd5, 0xd7, 0xd6]),
            ([0x2d, 0x26, 0x31, 0x4c], [0x4d, 0x7e, 0xbd, 0xf8]),
        ];
        for (input, output) in columns {
            let mut state = [0_u8; 16];
            let mut expected = [0_u8; 16];
            state[4..8].copy_from_slice(&input);
            expected[4..8].copy_from_slice(&output);
            assert_eq!(bytes(mix_columns(u128::from_le_bytes(state))), expected);
            assert_eq!(bytes(inverse_mix_columns(u128::from_le_bytes(expected))), state);
        }
    }

    #[test]
    fn shift_rows_moves_row_r_left_by_r() {
        let mut state = [0_u8; 16];
        for (index, byte) in state.iter_mut().enumerate() {
            *byte = u8::try_from(index).unwrap();
        }
        let shifted = bytes(shuffle(u128::from_le_bytes(state), &SHIFT_ROWS));
        for row in 0..4 {
            for column in 0..4 {
                assert_eq!(shifted[row + 4 * column], state[row + 4 * ((column + row) % 4)]);
            }
        }
        assert_eq!(shuffle(shuffle(u128::from_le_bytes(state), &SHIFT_ROWS), &INVERSE_SHIFT_ROWS), u128::from_le_bytes(state));
    }
}
