use host_browser::abi;
use host_browser::js::{self, Js, OWN_MEMORY};

use crate::harness::{Case, Verdict, ensure, ensure_eq, sync};

const SHARED_BYTES: usize = 16;
const OFFSET: usize = 4;
const SENT: [u8; 4] = [1, 2, 3, 4];
const GROWTH_BYTES: usize = 48 * 1024 * 1024;
const OUTSIDE_START: usize = 12;
const OUTSIDE_LENGTH: usize = 8;
const TOP_BIT_OFFSET: usize = 0x8000_0000;
const FILL_VALUE: u8 = 9;
const GUEST_PAGES: u32 = 1;
const HIGH_PAGES: u32 = 33_600;
const HIGH_ADDRESS: usize = 0x8001_0000;

pub fn cases() -> Vec<Case> {
    vec![
        sync(
            "copies bytes between the memory of a module and a shared buffer",
            copies_between_memory_and_a_buffer,
        ),
        sync("follows the memory of the module when it grew", follows_a_memory_that_grew),
        sync(
            "refuses a range outside a buffer and one whose offset has its top bit set",
            refuses_ranges_outside,
        ),
        sync("fills a range of a buffer with zeros and leaves the rest", zero_fills_a_range),
        sync("copies between two buffers and reports the length of each", copies_between_two_buffers),
        sync("makes a memory the page can share", makes_a_shared_memory),
        sync(
            "copies bytes at an address above two gigabytes of a shared memory and back",
            copies_above_two_gigabytes,
        ),
    ]
}

fn copies_between_memory_and_a_buffer() -> Verdict {
    let shared = abi::new_shared_buffer(SHARED_BYTES);
    abi::copy_from_memory(shared, OFFSET, OWN_MEMORY, &SENT);
    let mut back = [0_u8; SENT.len()];
    abi::copy_to_memory(OWN_MEMORY, &mut back, shared, OFFSET);
    abi::release(shared);
    ensure_eq(&back, &SENT, "the bytes that came back")
}

fn follows_a_memory_that_grew() -> Verdict {
    let buffer = abi::new_buffer(SHARED_BYTES);
    let grown = vec![FILL_VALUE; GROWTH_BYTES];
    abi::copy_from_memory(buffer, 0, OWN_MEMORY, &grown[GROWTH_BYTES - SENT.len()..]);
    let mut back = [0_u8; SENT.len()];
    abi::copy_to_memory(OWN_MEMORY, &mut back, buffer, 0);
    abi::release(buffer);
    ensure_eq(&back, &[FILL_VALUE; SENT.len()], "the bytes read from the end of the grown memory")
}

fn refuses_ranges_outside() -> Verdict {
    let buffer = abi::new_buffer(SHARED_BYTES);
    let past_the_end = js::view_of(buffer, OUTSIDE_START, OUTSIDE_LENGTH).is_err();
    let top_bit = js::view_of(buffer, TOP_BIT_OFFSET, 1).is_err();
    abi::release(buffer);
    ensure(past_the_end, || "a range past the end of the buffer was accepted".to_owned())?;
    ensure(top_bit, || "an offset with its top bit set wrapped around instead of being refused".to_owned())
}

fn zero_fills_a_range() -> Verdict {
    let buffer = abi::new_buffer(SHARED_BYTES);
    abi::copy_from_memory(buffer, 0, OWN_MEMORY, &[FILL_VALUE; SHARED_BYTES]);
    abi::zero_fill(buffer, OFFSET, OFFSET);
    let mut all = [0_u8; SHARED_BYTES];
    abi::copy_to_memory(OWN_MEMORY, &mut all, buffer, 0);
    abi::release(buffer);
    let zeroed = all.iter().enumerate().all(|(at, byte)| (*byte == 0) == (OFFSET..OFFSET * 2).contains(&at));
    ensure(zeroed, || format!("zeros are not exactly in {OFFSET}..{}: {all:?}", OFFSET * 2))
}

fn copies_between_two_buffers() -> Verdict {
    let (from, to) = (abi::new_buffer(SHARED_BYTES), abi::new_shared_buffer(SHARED_BYTES * 2));
    abi::copy_from_memory(from, 0, OWN_MEMORY, &SENT);
    abi::copy_between(to, SHARED_BYTES, from, 0, SENT.len());
    let mut back = [0_u8; SENT.len()];
    abi::copy_to_memory(OWN_MEMORY, &mut back, to, SHARED_BYTES);
    let lengths = (abi::length_of(from), abi::length_of(to));
    abi::release(from);
    abi::release(to);
    ensure_eq(&back, &SENT, "the bytes copied between buffers")?;
    ensure_eq(&lengths, &(SHARED_BYTES as u64, SHARED_BYTES as u64 * 2), "the lengths")
}

fn makes_a_shared_memory() -> Verdict {
    let memory = abi::new_memory(GUEST_PAGES, true).map_err(abi::error_message_of)?;
    let shared = js::buffer_of(memory).is_ok_and(|buffer| buffer.instance_of("SharedArrayBuffer"));
    abi::release(memory);
    ensure(shared, || "the buffer of a shared memory is not a SharedArrayBuffer".to_owned())
}

fn copies_above_two_gigabytes() -> Verdict {
    let memory = abi::new_memory(HIGH_PAGES, true).map_err(abi::error_message_of)?;
    abi::copy_from_memory(memory, HIGH_ADDRESS, OWN_MEMORY, &SENT);
    let mut back = [0_u8; SENT.len()];
    abi::copy_to_memory(OWN_MEMORY, &mut back, memory, HIGH_ADDRESS);
    abi::release(memory);
    ensure_eq(&back, &SENT, "the bytes copied above two gigabytes")
}
