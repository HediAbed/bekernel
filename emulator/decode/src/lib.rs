#![cfg_attr(target_arch = "wasm64", feature(simd_wasm64))]
#![no_std]

#[cfg(test)]
extern crate std;

#[cfg(feature = "panic-trap")]
mod abi;
mod branch;
mod classify;
mod decode;
mod dp_imm;
mod dp_reg;
mod ldst;
mod literal;
mod masks;
mod op;
mod pair;
mod single;
mod slots;

pub const SMP: bool = cfg!(target_feature = "atomics");

pub use decode::{decode, load_into_zero, pc_relative_target};
pub use op::{Decoded, Kind, Op, RETURN_FORM};
