#![allow(unsafe_code)]

use crate::ring::render_block;

#[link(wasm_import_module = "ring")]
unsafe extern "C" {
    pub(crate) safe fn load(word: u32) -> i32;
    pub(crate) safe fn store(word: u32, value: i32);
    pub(crate) safe fn add(word: u32, amount: i32);
    pub(crate) safe fn sample(index: u32) -> i32;
    pub(crate) safe fn store_sample(index: u32, value: i32);
}

#[unsafe(no_mangle)]
pub extern "C" fn render(frames: u32) -> u32 {
    let frames = usize::try_from(frames).unwrap_or_default();
    u32::try_from(render_block(frames)).unwrap_or_default()
}
