#![cfg(target_arch = "wasm32")]

mod abi;
mod audio;
mod boot;
mod clipboard;
mod config;
mod console;
mod desktop;
mod events;
mod input;
mod page;
mod platform;
mod screen;
mod session;
mod status;

pub use desktop::start;
pub use platform::platform;
