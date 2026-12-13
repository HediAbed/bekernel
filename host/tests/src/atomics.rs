use host_browser::abi;

use crate::harness::{Case, Verdict, ensure_eq, sync};

const WORDS: usize = 4;
const WORD_BYTES: usize = 4;
const START: i32 = 5;
const ADDED: i32 = 3;
const REPLACED: i32 = 40;
const BITS: i32 = 0b1010;
const MORE_BITS: i32 = 0b0101;
const HALF_AT: usize = 6;
const HALF_VALUE: u16 = 0xBEEF;
const GUEST_PAGES: u32 = 1;
const NOT_THE_VALUE: i32 = START + 1;

pub fn cases() -> Vec<Case> {
    vec![
        sync("loads, stores and adds on a word of a shared buffer", loads_stores_and_adds),
        sync("combines the bits of a word with or and with and", combines_bits),
        sync("swaps a word and answers the one it held", swaps_a_word),
        sync("replaces a word only when it holds the expected value", compares_and_exchanges),
        sync(
            "gives a buffer that takes the handle of a released one none of the words of the old one",
            reused_handle,
        ),
        sync(
            "leaves the handle table as large as it was after buffers are used with atomics and released",
            leaves_no_handle,
        ),
        sync("stores and loads a half word at a byte offset of memory that is shared or not", half_words),
    ]
}

fn loads_stores_and_adds() -> Verdict {
    let buffer = abi::new_shared_buffer(WORDS * WORD_BYTES);
    abi::store(buffer, 1, START);
    abi::add(buffer, 1, ADDED);
    let found = (abi::load(buffer, 0), abi::load(buffer, 1));
    abi::release(buffer);
    ensure_eq(&found, &(0, START + ADDED), "the first two words")
}

fn combines_bits() -> Verdict {
    let buffer = abi::new_shared_buffer(WORDS * WORD_BYTES);
    abi::or_bits(buffer, 0, BITS);
    abi::or_bits(buffer, 0, MORE_BITS);
    abi::and_bits(buffer, 0, BITS);
    let found = abi::load(buffer, 0);
    abi::release(buffer);
    ensure_eq(&found, &BITS, "the word after or, or, and")
}

fn swaps_a_word() -> Verdict {
    let buffer = abi::new_shared_buffer(WORDS * WORD_BYTES);
    abi::store(buffer, 2, START);
    let held = abi::exchange(buffer, 2, REPLACED);
    let now = abi::load(buffer, 2);
    abi::release(buffer);
    ensure_eq(&(held, now), &(START, REPLACED), "the word held and the word now")
}

fn compares_and_exchanges() -> Verdict {
    let buffer = abi::new_shared_buffer(WORDS * WORD_BYTES);
    abi::store(buffer, 0, START);
    let refused = abi::exchange_word(buffer, 0, NOT_THE_VALUE, REPLACED);
    let kept = abi::load(buffer, 0);
    let accepted = abi::exchange_word(buffer, 0, START, REPLACED);
    let replaced = abi::load(buffer, 0);
    abi::release(buffer);
    ensure_eq(&(refused, kept, accepted, replaced), &(START, START, START, REPLACED), "the four answers")
}

fn half_words() -> Verdict {
    for shared in [false, true] {
        let memory = abi::new_memory(GUEST_PAGES, shared).map_err(abi::error_message_of)?;
        abi::store_half(memory, HALF_AT, HALF_VALUE);
        let found = abi::load_half(memory, HALF_AT);
        abi::release(memory);
        ensure_eq(&found, &HALF_VALUE, if shared { "a shared memory" } else { "a private memory" })?;
    }
    Ok(())
}

fn reused_handle() -> Verdict {
    let old = abi::new_shared_buffer(WORDS * WORD_BYTES);
    abi::store(old, 0, START);
    abi::release(old);
    let new = abi::new_shared_buffer(WORDS * WORD_BYTES);
    let found = abi::load(new, 0);
    abi::release(new);
    ensure_eq(&found, &0, "the first word of a new buffer")
}

fn leaves_no_handle() -> Verdict {
    let before = abi::live_handles();
    let buffer = abi::new_shared_buffer(WORDS * WORD_BYTES);
    abi::store(buffer, 0, START);
    let _ = abi::load(buffer, 0);
    abi::store_half(buffer, HALF_AT, HALF_VALUE);
    abi::release(buffer);
    ensure_eq(&abi::live_handles(), &before, "the handles in use")
}
