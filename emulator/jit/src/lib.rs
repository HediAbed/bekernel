#![no_std]

#[cfg(test)]
extern crate std;

pub mod abi;
pub mod chain;
pub mod control;
pub mod dispatch;
pub mod emit;
pub mod facts;
pub mod families;
pub mod flags;
pub mod gather;
pub mod host;
pub mod kills;
pub mod locals;
pub mod member;
pub mod module;
pub mod offsets;
pub mod placement;
pub mod policy;
pub mod pool;
pub mod prologue;
pub mod region;
pub mod simd;
pub mod slots;
pub mod spans;
pub mod tables;
#[cfg(test)]
pub mod test_support;
pub mod usage;
pub mod wasm;

#[cfg(test)]
mod tests;
