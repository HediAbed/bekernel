mod aes;
mod cases;
mod sha1;
mod sha256;
mod sha3;
mod sha512;
mod sha_register;

use kwemu_state::Exit;
use kwemu_state::{Registers, Vector};

use crate::context::Context;
use crate::error::MemoryFault;
use crate::memory::Memory;
use crate::route::Group;

pub use cases::{PATTERNS, PROFILE};

pub const GROUPS: &[Group] = &[Group::Crypto];

const AES_MASK: u32 = 0xff3e_0c00;
const AES_VALUE: u32 = 0x4e28_0800;
const SHA_THREE_REGISTER_MASK: u32 = 0xff20_8c00;
const SHA_THREE_REGISTER_VALUE: u32 = 0x5e00_0000;
const SHA_TWO_REGISTER_MASK: u32 = 0xff3e_0c00;
const SHA_TWO_REGISTER_VALUE: u32 = 0x5e28_0800;
const SHA512_THREE_REGISTER_MASK: u32 = 0xffe0_b000;
const SHA512_THREE_REGISTER_VALUE: u32 = 0xce60_8000;
const SHA512_TWO_REGISTER_MASK: u32 = 0xffff_f000;
const SHA512_TWO_REGISTER_VALUE: u32 = 0xcec0_8000;
const FOUR_REGISTER_MASK: u32 = 0xff80_8000;
const FOUR_REGISTER_VALUE: u32 = 0xce00_0000;
const XAR_MASK: u32 = 0xffe0_0000;
const XAR_VALUE: u32 = 0xce80_0000;

fn vector(regs: &Registers, number: u32) -> u128 {
    u128::from(regs.v[number as usize])
}

fn set_vector(regs: &mut Registers, number: u32, value: u128) {
    regs.v[number as usize] = Vector::from(value);
}

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, _group: Group, word: u32) -> Result<Exit, MemoryFault> {
    Ok(if word & AES_MASK == AES_VALUE {
        aes::exec(cx, word)
    } else if word & SHA_THREE_REGISTER_MASK == SHA_THREE_REGISTER_VALUE {
        sha_register::three(cx, word)
    } else if word & SHA_TWO_REGISTER_MASK == SHA_TWO_REGISTER_VALUE {
        sha_register::two(cx, word)
    } else if word & SHA512_THREE_REGISTER_MASK == SHA512_THREE_REGISTER_VALUE {
        sha512::three_register(cx, word)
    } else if word & SHA512_TWO_REGISTER_MASK == SHA512_TWO_REGISTER_VALUE {
        sha512::two_register(cx, word)
    } else if word & FOUR_REGISTER_MASK == FOUR_REGISTER_VALUE {
        sha3::four_register(cx, word)
    } else if word & XAR_MASK == XAR_VALUE {
        sha3::xar_instruction(cx, word)
    } else {
        cx.illegal(word)
    })
}
