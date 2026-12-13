use device_wasi::{Errno, random_get};

use crate::support::{DATA, Fake};

const BROWSER_LIMIT: usize = 65536;

#[test]
fn asks_for_entropy_in_pieces_a_browser_accepts_and_fills_all_of_it() {
    let mut fake = Fake::new();
    random_get(&mut fake, DATA, 70000).unwrap();
    assert_eq!(fake.random_requests, [BROWSER_LIMIT, 70000 - BROWSER_LIMIT]);
    let filled = fake.get(DATA, 70000);
    assert!(filled.windows(2).all(|pair| pair[1] == pair[0].wrapping_add(1)));
}

#[test]
fn leaves_memory_alone_when_the_range_does_not_fit() {
    let mut fake = Fake::new();
    let before = fake.snapshot();
    let start = fake.past_the_end() - 8;
    assert_eq!(random_get(&mut fake, start, 70000).unwrap_err().errno(), Errno::Fault);
    assert_eq!(fake.snapshot(), before);
    assert_eq!(fake.random_requests, Vec::<usize>::new());
}

#[test]
fn asks_nothing_for_nothing_even_at_an_address_that_does_not_exist() {
    let mut fake = Fake::new();
    random_get(&mut fake, u32::MAX, 0).unwrap();
    assert_eq!(fake.random_requests, Vec::<usize>::new());
}

#[test]
fn fills_the_very_last_bytes_of_memory() {
    let mut fake = Fake::new();
    let start = fake.past_the_end() - 3;
    random_get(&mut fake, start, 3).unwrap();
    assert_eq!(fake.get(start, 3), [1, 2, 3]);
}

#[test]
fn stops_filling_when_the_entropy_source_fails_and_leaves_memory_alone() {
    let mut fake = Fake::new();
    let before = fake.snapshot();
    fake.host.failing = true;
    assert_eq!(random_get(&mut fake, DATA, 10).unwrap_err(), device_wasi::WasiError::ImportFailed);
    assert_eq!(fake.snapshot(), before);
}
