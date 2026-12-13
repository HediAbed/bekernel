use host_browser::abi;
use host_browser::js::OWN_MEMORY;

use crate::harness::{Case, Verdict, ensure_eq, sync};

const ROUNDS: usize = 2_000;
const BYTES: usize = 32;
const TIMER_MS: f64 = 1_000.0;
const TOKEN: u32 = 1;
const TAG: u32 = 0;

pub fn cases() -> Vec<Case> {
    vec![sync(
        "keeps the handle table the same size across many clock reads, timers, copies and atomics",
        keeps_the_table_flat,
    )]
}

fn one_round(buffer: host_core::Handle, scratch: &mut [u8; BYTES]) {
    let _ = abi::monotonic();
    let _ = abi::now();
    abi::fill_random(scratch);
    abi::clear_timer(abi::start_timer(TIMER_MS, TAG, TOKEN));
    abi::copy_from_memory(buffer, 0, OWN_MEMORY, scratch);
    abi::copy_to_memory(OWN_MEMORY, scratch, buffer, 0);
    abi::store(buffer, 0, 1);
    let _ = abi::load(buffer, 0);
    let _ = abi::length_of(buffer);
}

fn keeps_the_table_flat() -> Verdict {
    let buffer = abi::new_shared_buffer(BYTES);
    let mut scratch = [0_u8; BYTES];
    one_round(buffer, &mut scratch);
    let before = abi::live_handles();
    for _ in 0..ROUNDS {
        one_round(buffer, &mut scratch);
    }
    let after = abi::live_handles();
    abi::release(buffer);
    ensure_eq(&after, &before, "the handles in use after the rounds")
}
