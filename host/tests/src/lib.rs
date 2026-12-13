#![cfg(target_arch = "wasm32")]

mod abi;
mod adapters;
mod atomics;
mod blocks;
mod boot;
mod bridges;
mod buffers;
mod cpus;
mod desk;
mod dom;
mod engine;
mod errors;
mod glue;
mod handles;
mod harness;
mod http;
mod isolated;
mod kernel;
mod kernels;
mod linking;
mod objects;
mod opfs;
mod pages;
mod screens;
mod time;
mod workers;
