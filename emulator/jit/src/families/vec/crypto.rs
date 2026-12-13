use kwemu_state::field::{Bit, Field};
use kwemu_state::isa::Feature;

use super::common::regs3;
use super::kind::{Kind, V};
use super::select::SIZE_B;

const AES_MASK: u32 = 0xff3e_0c00;
const AES_VALUE: u32 = 0x4e28_0800;
const SHA_THREE_MASK: u32 = 0xff20_8c00;
const SHA_THREE_VALUE: u32 = 0x5e00_0000;
const SHA_TWO_MASK: u32 = 0xff3e_0c00;
const SHA_TWO_VALUE: u32 = 0x5e28_0800;
const SHA512_THREE_MASK: u32 = 0xffe0_b000;
const SHA512_THREE_VALUE: u32 = 0xce60_8000;
const SHA512_TWO_MASK: u32 = 0xffff_f000;
const SHA512_TWO_VALUE: u32 = 0xcec0_8000;
const OPCODE_16_12: Field = Field::new(16, 12);
const SHA_OPCODE: Field = Field::new(14, 12);
const SHA512_RESERVED: Bit = Bit::new(14);
const SHA512_OPERATION: Field = Field::new(11, 10);
const AES_OPCODE_ENCRYPT: u32 = 0b00100;
const AES_OPCODE_DECRYPT: u32 = 0b00101;
const AES_OPCODE_MIX: u32 = 0b00110;
const AES_OPCODE_INVERSE_MIX: u32 = 0b00111;
const SHA_FIRST_SHA2: u32 = 4;
const SHA_OP_1C: u32 = 0;
const SHA_OP_1P: u32 = 1;
const SHA_OP_1M: u32 = 2;
const SHA_OP_1SU0: u32 = 3;
const SHA_OP_256H: u32 = 4;
const SHA_OP_256H2: u32 = 5;
const SHA_OP_256SU1: u32 = 6;
const SHA_TWO_1H: u32 = 0;
const SHA_TWO_1SU1: u32 = 1;
const SHA_TWO_256SU0: u32 = 2;
const SHA512_OP_H: u32 = 0;
const SHA512_OP_H2: u32 = 1;
const SHA512_OP_SU1: u32 = 2;
const SHA512_TWO_OPERATION: u32 = 0;

pub fn decode(raw: u32) -> Option<V> {
    let v = regs3(raw, Kind::Aese);
    if raw & AES_MASK == AES_VALUE {
        return aes(raw, v);
    }
    if raw & SHA_THREE_MASK == SHA_THREE_VALUE {
        return sha_three(raw, v);
    }
    if raw & SHA_TWO_MASK == SHA_TWO_VALUE {
        return sha_two(raw, v);
    }
    if raw & SHA512_THREE_MASK == SHA512_THREE_VALUE {
        return sha512_three(raw, v);
    }
    if raw & SHA512_TWO_MASK == SHA512_TWO_VALUE {
        return sha512_two(raw, v);
    }
    None
}

fn aes(raw: u32, mut v: V) -> Option<V> {
    if v.size != SIZE_B {
        return None;
    }
    v.feat = Some(Feature::Aes);
    v.k = match OPCODE_16_12.get(raw) {
        AES_OPCODE_ENCRYPT => Kind::Aese,
        AES_OPCODE_DECRYPT => Kind::Aesd,
        AES_OPCODE_MIX => Kind::Aesmc,
        AES_OPCODE_INVERSE_MIX => Kind::Aesimc,
        _ => return None,
    };
    Some(v)
}

fn sha_three(raw: u32, mut v: V) -> Option<V> {
    if v.size != SIZE_B {
        return None;
    }
    let op = SHA_OPCODE.get(raw);
    v.feat = Some(if op < SHA_FIRST_SHA2 { Feature::Sha1 } else { Feature::Sha2 });
    v.k = match op {
        SHA_OP_1C => Kind::Sha1c,
        SHA_OP_1P => Kind::Sha1p,
        SHA_OP_1M => Kind::Sha1m,
        SHA_OP_1SU0 => Kind::Sha1su0,
        SHA_OP_256H => Kind::Sha256h,
        SHA_OP_256H2 => Kind::Sha256h2,
        SHA_OP_256SU1 => Kind::Sha256su1,
        _ => return None,
    };
    Some(v)
}

fn sha_two(raw: u32, mut v: V) -> Option<V> {
    if v.size != SIZE_B {
        return None;
    }
    let (k, feat) = match OPCODE_16_12.get(raw) {
        SHA_TWO_1H => (Kind::Sha1h, Feature::Sha1),
        SHA_TWO_1SU1 => (Kind::Sha1su1, Feature::Sha1),
        SHA_TWO_256SU0 => (Kind::Sha256su0, Feature::Sha2),
        _ => return None,
    };
    v.k = k;
    v.feat = Some(feat);
    Some(v)
}

fn sha512_three(raw: u32, mut v: V) -> Option<V> {
    if SHA512_RESERVED.is_set(raw) {
        return None;
    }
    v.feat = Some(Feature::Sha512);
    v.k = match SHA512_OPERATION.get(raw) {
        SHA512_OP_H => Kind::Sha512h,
        SHA512_OP_H2 => Kind::Sha512h2,
        SHA512_OP_SU1 => Kind::Sha512su1,
        _ => return None,
    };
    Some(v)
}

fn sha512_two(raw: u32, mut v: V) -> Option<V> {
    if SHA512_OPERATION.get(raw) != SHA512_TWO_OPERATION {
        return None;
    }
    v.k = Kind::Sha512su0;
    v.feat = Some(Feature::Sha512);
    Some(v)
}
