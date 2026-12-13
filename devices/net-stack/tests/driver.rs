#![allow(clippy::unwrap_used, clippy::panic, clippy::cast_possible_truncation)]

mod support;

use device_kit::fake::FakeHost;
use device_net_stack::driver::{Driver, MALFORMED_FRAME_LOG, MAX_TX_FRAME, report};
use device_net_stack::{Config, Fault, Stack, Stop};
use support::fake::{Call, Fake};
use support::frames::{GATEWAY, GUEST_MAC, arp_request};

const MEMORY_BYTES: usize = 4096;
const FRAME_AT: u64 = 128;

fn stack() -> Stack {
    Stack::new(Config { host_loopback: true, mtu: None, has_tunnel: false }, GUEST_MAC)
}

fn guest_with(frame: &[u8]) -> FakeHost {
    let mut host = FakeHost::with_memory(MEMORY_BYTES);
    host.memory[128..128 + frame.len()].copy_from_slice(frame);
    host
}

fn transmit(driver: &Driver, stack: &Stack, env: &mut Fake, host: &mut FakeHost, length: usize) {
    let frame = driver.accept(host, FRAME_AT, i64::try_from(length).unwrap()).unwrap();
    driver.process(stack, env, frame);
}

#[test]
fn a_frame_read_from_the_guest_reaches_the_stack_and_is_answered() {
    let request = arp_request(GATEWAY);
    let mut host = guest_with(&request);
    let (driver, stack, mut env) = (Driver::default(), stack(), Fake::with_udp());
    transmit(&driver, &stack, &mut env, &mut host, request.len());
    let frames = env.take_frames();
    assert_eq!(frames.len(), 1);
    assert_eq!(&frames[0][..6], &GUEST_MAC);
}

#[test]
fn only_a_malformed_frame_is_logged_with_the_text_the_javascript_stack_logs() {
    let mut env = Fake::with_udp();
    report(&mut env, Ok(()));
    report(&mut env, Err(Stop::ImportFailed));
    assert_eq!(env.calls, vec![]);
    report(&mut env, Err(Stop::Malformed(Fault::OutOfBounds)));
    assert_eq!(env.calls, vec![Call::Log(MALFORMED_FRAME_LOG.to_owned())]);
}

#[test]
fn a_failing_import_is_left_to_the_host_to_report() {
    let request = arp_request(GATEWAY);
    let mut host = guest_with(&request);
    let (driver, stack, mut env) = (Driver::default(), stack(), Fake::with_udp());
    env.fail_on("emit");
    transmit(&driver, &stack, &mut env, &mut host, request.len());
    assert_eq!(env.calls, vec![]);
}

#[test]
fn bursts_reuse_the_same_buffer_without_leaking_the_previous_frame() {
    let request = arp_request(GATEWAY);
    let short = [0_u8; 5];
    let mut host = guest_with(&request);
    let (driver, stack, mut env) = (Driver::default(), stack(), Fake::with_udp());
    for _ in 0..3 {
        transmit(&driver, &stack, &mut env, &mut host, request.len());
    }
    transmit(&driver, &stack, &mut env, &mut host, short.len());
    transmit(&driver, &stack, &mut env, &mut host, request.len());
    assert_eq!(env.take_frames().len(), 4);
}

#[test]
fn the_largest_frame_the_guest_driver_may_send_is_accepted_and_one_more_byte_is_not() {
    let mut host = FakeHost::with_memory(MAX_TX_FRAME + 2 * MEMORY_BYTES);
    let driver = Driver::default();
    let largest = i64::try_from(MAX_TX_FRAME).unwrap();
    assert_eq!(driver.accept(&mut host, FRAME_AT, largest).unwrap().len(), MAX_TX_FRAME);
    assert!(driver.accept(&mut host, FRAME_AT, largest + 1).is_err());
}
