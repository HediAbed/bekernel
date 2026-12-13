use host_browser::abi::{self, Bridge};
use host_browser::js::{Js, OWN_MEMORY};
use host_browser::request;
use host_core::Handle;

use crate::harness::{Case, Run, Verdict, asynchronous, ensure, ensure_eq, in_worker, sync};

const GUEST_PAGES: u32 = 1;
const BYTES: [u8; 5] = [9, 8, 7, 6, 5];
const GUEST_AT: usize = 100;
const RING_AT: usize = 64;
const COUNTER_AT: usize = 8;
const WORD_AT: usize = 16;
const WORD_BYTES: usize = 4;
const RAISED_BITS: u32 = 0b1010;
const MORE_BITS: u32 = 0b0101;
const START_VALUE: i32 = 5;
const ADDED: i32 = 3;
const REPLACED: i32 = 40;
const WAIT_MS: u32 = 50;
const WAITER_MS: f64 = 5_000.0;
const WAIT_TOKEN: u32 = 0;
const MISSING: &str = "nowhere";

pub fn cases() -> Vec<Case> {
    vec![
        sync("copies bytes from a private guest memory into the memory of the machine and back", || {
            copies(false)
        }),
        sync("copies bytes from a shared guest memory into the memory of the machine and back", || {
            copies(true)
        }),
        sync("sets bits of a word of a private guest memory without clearing the ones it has", || {
            raises(false)
        }),
        sync("sets bits of a word of a shared guest memory without clearing the ones it has", || {
            raises(true)
        }),
        asynchronous(
            "wakes whoever waits on the word of shared guest memory it sets bits of",
            wakes_a_waiter,
        ),
        sync("copies guest bytes into the console ring", copies_into_the_ring),
        sync("loads, stores, adds to, exchanges and notifies words of the console ring", ring_words),
        in_worker(sync(
            "a wait in a worker returns at once for a word that changed and after the timeout for one that did not",
            waits_in_a_worker,
        )),
        sync("refuses a bridge that lacks a function the machine names", refuses_a_missing_function),
    ]
}

fn names() -> String {
    host_core::bridge::names()
}

fn memory(shared: bool) -> Result<Handle, String> {
    abi::new_memory(GUEST_PAGES, shared).map_err(abi::error_message_of)
}

fn ring() -> Result<Handle, String> {
    abi::new_memory(host_core::console_ring_pages(), true).map_err(abi::error_message_of)
}

fn attached(shared: bool) -> Result<(Bridge, Handle, Handle), String> {
    let guest = memory(shared)?;
    let ring = ring()?;
    let bridge = abi::attach_bridge(guest, Some(ring), &names()).map_err(abi::error_message_of)?;
    Ok((bridge, guest, ring))
}

fn read(memory: Handle, at: usize, length: usize) -> Vec<u8> {
    let mut bytes = vec![0; length];
    abi::copy_to_memory(OWN_MEMORY, &mut bytes, memory, at);
    bytes
}

fn copies(shared: bool) -> Verdict {
    let (bridge, guest, _) = attached(shared)?;
    abi::copy_from_memory(guest, GUEST_AT, OWN_MEMORY, &BYTES);
    let mut own = [0_u8; BYTES.len()];
    bridge.guest_to_own(GUEST_AT, &mut own);
    ensure_eq(&own, &BYTES, "the bytes copied into the memory of the machine")?;
    bridge.own_to_guest(GUEST_AT + BYTES.len(), &BYTES);
    ensure_eq(&read(guest, GUEST_AT + BYTES.len(), BYTES.len()), &BYTES.to_vec(), "the bytes copied back")
}

fn raises(shared: bool) -> Verdict {
    let (bridge, guest, _) = attached(shared)?;
    bridge.guest_raise(WORD_AT, RAISED_BITS);
    bridge.guest_raise(WORD_AT, MORE_BITS);
    let word = abi::load(guest, WORD_AT / WORD_BYTES).cast_unsigned();
    ensure_eq(&word, &(RAISED_BITS | MORE_BITS), "the word")
}

fn wakes_a_waiter() -> Run {
    Box::pin(async {
        let (bridge, guest, _) = attached(true)?;
        let (tag, outcome) = request(|event| event.value().text());
        abi::wait_word_async(guest, WORD_AT / WORD_BYTES, 0, WAITER_MS, tag, WAIT_TOKEN);
        bridge.guest_raise(WORD_AT, RAISED_BITS);
        ensure_eq(&outcome.await.as_str(), &"ok", "how the wait ended")
    })
}

fn copies_into_the_ring() -> Verdict {
    let (bridge, guest, ring) = attached(true)?;
    abi::copy_from_memory(guest, GUEST_AT, OWN_MEMORY, &BYTES);
    bridge.guest_to_ring(RING_AT, GUEST_AT, BYTES.len());
    ensure_eq(&read(ring, RING_AT, BYTES.len()), &BYTES.to_vec(), "the bytes in the ring")
}

fn ring_words() -> Verdict {
    let (bridge, _, ring) = attached(true)?;
    let word = COUNTER_AT / WORD_BYTES;
    bridge.ring_store(COUNTER_AT, START_VALUE);
    ensure_eq(&abi::load(ring, word), &START_VALUE, "the stored word")?;
    bridge.ring_add(COUNTER_AT, ADDED);
    ensure_eq(&bridge.ring_load(COUNTER_AT), &(START_VALUE + ADDED), "the word after the addition")?;
    let kept = bridge.ring_compare_exchange(COUNTER_AT, START_VALUE, REPLACED);
    ensure_eq(&kept, &(START_VALUE + ADDED), "the word an exchange against another value returns")?;
    ensure_eq(&bridge.ring_load(COUNTER_AT), &(START_VALUE + ADDED), "the word after the failed exchange")?;
    let replaced = bridge.ring_compare_exchange(COUNTER_AT, START_VALUE + ADDED, REPLACED);
    ensure_eq(&replaced, &(START_VALUE + ADDED), "the word an exchange returns")?;
    ensure_eq(&bridge.ring_load(COUNTER_AT), &REPLACED, "the word after the exchange")?;
    bridge.ring_notify(WORD_AT);
    Ok(())
}

fn elapsed_waiting(bridge: Bridge, stored: i32) -> f64 {
    bridge.ring_store(WORD_AT, stored);
    let started = abi::monotonic();
    bridge.ring_wait(WORD_AT, START_VALUE, WAIT_MS);
    abi::monotonic() - started
}

fn waits_in_a_worker() -> Verdict {
    let (bridge, _, _) = attached(true)?;
    let changed = elapsed_waiting(bridge, START_VALUE + 1);
    let unchanged = elapsed_waiting(bridge, START_VALUE);
    ensure(changed < f64::from(WAIT_MS), || format!("a changed word waited {changed} ms"))?;
    ensure(unchanged >= f64::from(WAIT_MS), || format!("an unchanged word waited only {unchanged} ms"))
}

fn refuses_a_missing_function() -> Verdict {
    let guest = memory(false)?;
    let wanted = format!("{}\n{MISSING}", names());
    let Err(error) = abi::attach_bridge(guest, None, &wanted) else {
        return Err("a bridge that lacks a function was accepted".to_owned());
    };
    let message = abi::error_message_of(error);
    ensure(message.contains(&format!("does not provide {MISSING}")), || {
        format!("the refusal was {message:?}")
    })
}
