use device_wasi::{Errno, MAX_SUBSCRIPTIONS, PollStart, WasiError};

use crate::support::{Fake, machine, open};

const SUBSCRIPTIONS: u32 = 0x400;
const EVENTS: u32 = 0x800;
const EVENT_COUNT: u32 = 0x7f0;
const CLOCK_EVENT: u8 = 0;
const READ: u8 = 1;
const WRITE: u8 = 2;
const SUBSCRIPTION_BYTES: u32 = 48;
const EVENT_BYTES: usize = 32;

fn clock(userdata: u64, clock: u32, timeout: u64, absolute: bool) -> [u8; 48] {
    let mut record = [0_u8; 48];
    record[..8].copy_from_slice(&userdata.to_le_bytes());
    record[8] = CLOCK_EVENT;
    record[16..20].copy_from_slice(&clock.to_le_bytes());
    record[24..32].copy_from_slice(&timeout.to_le_bytes());
    record[40] = u8::from(absolute);
    record
}

fn descriptor(userdata: u64, tag: u8, descriptor: u32) -> [u8; 48] {
    let mut record = [0_u8; 48];
    record[..8].copy_from_slice(&userdata.to_le_bytes());
    record[8] = tag;
    record[16..20].copy_from_slice(&descriptor.to_le_bytes());
    record
}

fn begin(wasi: &device_wasi::Wasi, fake: &mut Fake, records: &[[u8; 48]]) -> Result<PollStart, WasiError> {
    let table: Vec<u8> = records.iter().flatten().copied().collect();
    fake.put(SUBSCRIPTIONS, &table);
    fake.put(EVENTS, &[0xaa; 256]);
    let count = u32::try_from(records.len()).unwrap();
    wasi.poll_begin(fake, SUBSCRIPTIONS, EVENTS, count, EVENT_COUNT)
}

fn event(fake: &Fake, index: usize) -> (u64, u16, u8, u64, Vec<u8>) {
    let record = fake.get(EVENTS + u32::try_from(index * EVENT_BYTES).unwrap(), EVENT_BYTES);
    let userdata = u64::from_le_bytes(record[..8].try_into().unwrap());
    let error = u16::from_le_bytes(record[8..10].try_into().unwrap());
    let nbytes = u64::from_le_bytes(record[16..24].try_into().unwrap());
    let padding = [&record[11..16], &record[24..32]].concat();
    (userdata, error, record[10], nbytes, padding)
}

#[test]
fn refuses_no_subscriptions_and_a_count_the_table_cannot_hold() {
    let (wasi, mut fake) = machine(&[]);
    assert_eq!(
        wasi.poll_begin(&mut fake, SUBSCRIPTIONS, EVENTS, 0, EVENT_COUNT),
        Err(WasiError::InvalidArgument)
    );
    let error = wasi.poll_begin(&mut fake, SUBSCRIPTIONS, EVENTS, MAX_SUBSCRIPTIONS + 1, EVENT_COUNT);
    assert_eq!(error, Err(WasiError::InvalidArgument));
    let error = wasi.poll_begin(&mut fake, SUBSCRIPTIONS, EVENTS, u32::MAX, EVENT_COUNT);
    assert_eq!(error, Err(WasiError::InvalidArgument));
    let beyond_memory = fake.past_the_end() / 48 + 1;
    let error = wasi.poll_begin(&mut fake, SUBSCRIPTIONS, EVENTS, beyond_memory, EVENT_COUNT).unwrap_err();
    assert_eq!(error.errno(), Errno::Fault);
}

#[test]
fn takes_exactly_the_most_subscriptions_it_accepts_and_forgets_a_wait_once_it_is_over() {
    let (wasi, mut fake) = machine(&[]);
    let table_bytes = usize::try_from(MAX_SUBSCRIPTIONS).unwrap() * 48;
    fake.host = device_kit::fake::FakeHost::with_memory(table_bytes * 3);
    let events = u32::try_from(table_bytes).unwrap();
    let count_at = events * 2 + 64;
    let mut table = descriptor(0, READ, 0).to_vec().repeat(usize::try_from(MAX_SUBSCRIPTIONS).unwrap());
    table.truncate(table_bytes - 48);
    table.extend_from_slice(&clock(1, 1, u64::MAX, false));
    fake.put(SUBSCRIPTIONS, &table);
    let started = wasi.poll_begin(&mut fake, SUBSCRIPTIONS, events, MAX_SUBSCRIPTIONS, count_at);
    assert_eq!(started, Ok(PollStart::Waiting));
    wasi.poll_complete(&mut fake).unwrap();
    assert_eq!(wasi.poll_complete(&mut fake), Err(WasiError::InvalidArgument));
}

#[test]
fn stops_polling_when_the_clock_cannot_be_read() {
    let (wasi, mut fake) = machine(&[]);
    fake.host.failing = true;
    let error = begin(&wasi, &mut fake, &[clock(1, 1, 5, false)]);
    assert_eq!(error, Err(WasiError::ImportFailed));
    assert_eq!(wasi.poll_complete(&mut fake), Err(WasiError::InvalidArgument));
    assert_eq!(fake.word(EVENT_COUNT), 0);
}

#[test]
fn stops_polling_when_the_console_queue_cannot_be_read() {
    let (wasi, mut fake) = machine(&[]);
    fake.stdin = b"x".to_vec();
    fake.host.failing = true;
    assert_eq!(begin(&wasi, &mut fake, &[descriptor(1, READ, 0)]), Err(WasiError::ImportFailed));
    assert_eq!(fake.word(EVENT_COUNT), 0);
}

#[test]
fn stops_working_out_a_wait_when_the_clock_cannot_be_read() {
    let (wasi, mut fake) = machine(&[]);
    begin(&wasi, &mut fake, &[clock(1, 1, 5_000_000, false)]).unwrap();
    fake.host.failing = true;
    assert_eq!(wasi.poll_wait_ms(&mut fake), Err(WasiError::ImportFailed));
    fake.host.failing = false;
    assert!(wasi.poll_wait_ms(&mut fake).unwrap() > 0.0);
}

#[test]
fn answers_a_thousand_subscriptions_in_one_poll() {
    let (wasi, mut fake) = machine(&[]);
    let table = vec![0_u8; 1000 * 48];
    fake.put(SUBSCRIPTIONS, &table);
    let events = 0x10000;
    let count_at = 0x1ff00;
    assert_eq!(wasi.poll_begin(&mut fake, SUBSCRIPTIONS, events, 1000, count_at), Ok(PollStart::Answered));
    assert_eq!(fake.word(count_at), 1000);
}

#[test]
fn waits_for_a_relative_deadline_and_reports_the_time_left() {
    let (wasi, mut fake) = machine(&[]);
    fake.now = 5_000;
    assert_eq!(begin(&wasi, &mut fake, &[clock(7, 1, 3_000_000, false)]), Ok(PollStart::Waiting));
    assert!((wasi.poll_wait_ms(&mut fake).unwrap() - 3.0).abs() < 1e-9);
    assert_eq!(fake.word(EVENT_COUNT), 0);
    fake.now = 3_004_000;
    assert!((wasi.poll_wait_ms(&mut fake).unwrap() - 0.001).abs() < 1e-9);
}

#[test]
fn answers_the_clock_event_once_the_deadline_is_reached_and_zeroes_the_record() {
    let (wasi, mut fake) = machine(&[]);
    fake.now = 5_000;
    begin(&wasi, &mut fake, &[clock(0xdead_beef_cafe, 1, 3_000_000, false)]).unwrap();
    fake.now = 3_005_000;
    wasi.poll_complete(&mut fake).unwrap();
    assert_eq!(fake.word(EVENT_COUNT), 1);
    assert_eq!(event(&fake, 0), (0xdead_beef_cafe, 0, CLOCK_EVENT, 0, vec![0; 13]));
    assert_eq!(wasi.poll_complete(&mut fake), Err(WasiError::InvalidArgument));
}

#[test]
fn counts_an_absolute_deadline_that_is_now_as_reached() {
    let (wasi, mut fake) = machine(&[]);
    fake.now = 900;
    assert_eq!(begin(&wasi, &mut fake, &[clock(1, 0, 900, true)]), Ok(PollStart::Answered));
    assert_eq!(begin(&wasi, &mut fake, &[clock(1, 0, 901, true)]), Ok(PollStart::Waiting));
}

#[test]
fn reads_the_clock_the_subscription_names() {
    let (wasi, mut fake) = machine(&[]);
    begin(&wasi, &mut fake, &[clock(1, 0, 10, false), clock(2, 3, 10, true), clock(3, 9, 10, false)])
        .unwrap();
    assert_eq!(&fake.clocks_read[..2], [0, 9]);
}

#[test]
fn reports_console_input_as_ready_with_the_bytes_queued() {
    let (wasi, mut fake) = machine(&[]);
    fake.stdin = b"seven!!".to_vec();
    assert_eq!(begin(&wasi, &mut fake, &[descriptor(9, READ, 0)]), Ok(PollStart::Answered));
    assert_eq!(event(&fake, 0), (9, 0, READ, 7, vec![0; 13]));
}

#[test]
fn keeps_waiting_while_the_console_is_quiet_and_wakes_for_input() {
    let (wasi, mut fake) = machine(&[]);
    let records = [descriptor(1, READ, 0), clock(2, 1, 1_000_000_000, false)];
    assert_eq!(begin(&wasi, &mut fake, &records), Ok(PollStart::Waiting));
    fake.stdin = b"ab".to_vec();
    wasi.poll_complete(&mut fake).unwrap();
    assert_eq!(fake.word(EVENT_COUNT), 1);
    assert_eq!(event(&fake, 0), (1, 0, READ, 2, vec![0; 13]));
}

#[test]
fn reports_a_wake_without_events_as_zero_events() {
    let (wasi, mut fake) = machine(&[]);
    begin(&wasi, &mut fake, &[descriptor(1, READ, 0)]).unwrap();
    fake.put_words(EVENT_COUNT, &[77]);
    wasi.poll_complete(&mut fake).unwrap();
    assert_eq!(fake.word(EVENT_COUNT), 0);
    assert_eq!(fake.get(EVENTS, 4), [0xaa; 4]);
}

#[test]
fn waits_only_as_long_as_the_nearest_clock_and_forever_without_one() {
    let (wasi, mut fake) = machine(&[]);
    let records = [clock(1, 1, 9_000_000, false), descriptor(2, READ, 0), clock(3, 1, 4_000_000, false)];
    begin(&wasi, &mut fake, &records).unwrap();
    assert!((wasi.poll_wait_ms(&mut fake).unwrap() - 4.0).abs() < 1e-9);
    begin(&wasi, &mut fake, &[descriptor(2, READ, 0)]).unwrap();
    assert_eq!(wasi.poll_wait_ms(&mut fake).unwrap(), f64::INFINITY);
}

#[test]
fn does_not_overflow_on_a_deadline_the_clock_can_never_reach() {
    let (wasi, mut fake) = machine(&[]);
    fake.now = u64::MAX;
    assert_eq!(begin(&wasi, &mut fake, &[clock(1, 1, u64::MAX, false)]), Ok(PollStart::Waiting));
    assert!(wasi.poll_wait_ms(&mut fake).unwrap() > 1.8e13);
}

#[test]
fn reports_what_a_descriptor_cannot_do_as_an_error_event() {
    let (wasi, mut fake) = machine(&[("initrd", b"0123456789")]);
    let file = open(&wasi, &mut fake, "initrd");
    let cases = [
        (descriptor(1, READ, 99), 8, 0),
        (descriptor(2, READ, 3), 8, 0),
        (descriptor(3, READ, 1), 8, 0),
        (descriptor(4, WRITE, 0), 8, 0),
        (descriptor(5, WRITE, 1), 0, 0),
        (descriptor(6, WRITE, file), 0, 0),
        (descriptor(7, 9, 1), 8, 0),
        (descriptor(8, READ, file), 0, 10),
    ];
    for (record, error, nbytes) in cases {
        assert_eq!(begin(&wasi, &mut fake, &[record]), Ok(PollStart::Answered));
        let found = event(&fake, 0);
        assert_eq!((found.1, found.3), (error, nbytes), "{record:?}");
    }
}

#[test]
fn answers_every_ready_subscription_in_order() {
    let (wasi, mut fake) = machine(&[]);
    fake.stdin = b"x".to_vec();
    let records = [descriptor(1, WRITE, 1), clock(2, 1, 1_000_000_000, false), descriptor(3, READ, 0)];
    assert_eq!(begin(&wasi, &mut fake, &records), Ok(PollStart::Answered));
    assert_eq!(fake.word(EVENT_COUNT), 2);
    assert_eq!((event(&fake, 0).0, event(&fake, 1).0), (1, 3));
}

#[test]
fn refuses_tables_and_results_beyond_memory() {
    let (wasi, mut fake) = machine(&[]);
    let beyond = fake.past_the_end();
    fake.put(SUBSCRIPTIONS, &descriptor(1, WRITE, 1));
    let table = beyond - SUBSCRIPTION_BYTES + 1;
    let faults = [
        wasi.poll_begin(&mut fake, table, EVENTS, 1, EVENT_COUNT),
        wasi.poll_begin(&mut fake, SUBSCRIPTIONS, beyond - 8, 1, EVENT_COUNT),
        wasi.poll_begin(&mut fake, SUBSCRIPTIONS, EVENTS, 1, beyond),
    ];
    for fault in faults {
        assert_eq!(fault.unwrap_err().errno(), Errno::Fault);
    }
}
