#![no_std]

#[cfg(test)]
extern crate std;

#[cfg(target_arch = "wasm64")]
mod abi;
mod contract;
pub mod lifecycle;
pub mod reference;

include!(concat!(env!("OUT_DIR"), "/header.rs"));
