use device_wasi::{Errno, MAX_IOVECS, WasiError};

use crate::support::{DATA, OUT, TABLE, machine, open};

const CONSOLE: u32 = 1;
const STDERR: u32 = 2;
const STDIN: u32 = 0;

#[test]
fn writes_every_buffer_to_the_console_in_order_and_counts_them() {
    let (wasi, mut fake) = machine(&[]);
    fake.put(DATA, b"abcxy");
    fake.put_words(TABLE, &[DATA, 3, DATA + 1, 0, DATA + 3, 2]);
    wasi.fd_write(&mut fake, CONSOLE, TABLE, 3, OUT).unwrap();
    assert_eq!(fake.console, [b"abc".to_vec(), b"xy".to_vec()]);
    assert_eq!(fake.word(OUT), 5);
    assert_eq!(fake.stderr, Vec::<u8>::new());
}

#[test]
fn sends_standard_error_to_its_own_sink() {
    let (wasi, mut fake) = machine(&[]);
    fake.put(DATA, b"panic");
    fake.put_words(TABLE, &[DATA, 5]);
    wasi.fd_write(&mut fake, STDERR, TABLE, 1, OUT).unwrap();
    assert_eq!(fake.stderr, b"panic");
    assert_eq!(fake.console, Vec::<Vec<u8>>::new());
}

#[test]
fn skips_a_buffer_of_no_bytes_whatever_its_address() {
    let (wasi, mut fake) = machine(&[]);
    fake.put_words(TABLE, &[u32::MAX, 0]);
    wasi.fd_write(&mut fake, CONSOLE, TABLE, 1, OUT).unwrap();
    assert_eq!(fake.console, Vec::<Vec<u8>>::new());
    assert_eq!(fake.word(OUT), 0);
}

#[test]
fn writes_only_to_the_output_descriptors() {
    let (wasi, mut fake) = machine(&[("initrd", b"x")]);
    let file = open(&wasi, &mut fake, "initrd");
    for descriptor in [STDIN, 3, file, 99, u32::MAX] {
        let error = wasi.fd_write(&mut fake, descriptor, u32::MAX, u32::MAX, OUT).unwrap_err();
        assert_eq!(error, WasiError::BadDescriptor, "{descriptor}");
    }
}

#[test]
fn refuses_a_table_that_does_not_fit_before_writing_anything() {
    let (wasi, mut fake) = machine(&[]);
    fake.put_words(TABLE, &[DATA, 3]);
    let table_end = fake.past_the_end() - 8;
    fake.put_words(table_end, &[DATA, 3]);
    let error = wasi.fd_write(&mut fake, CONSOLE, table_end, 2, OUT).unwrap_err();
    assert_eq!(error.errno(), Errno::Fault);
    assert_eq!(fake.console, Vec::<Vec<u8>>::new());
}

#[test]
fn hands_the_sinks_a_buffer_beyond_memory_whole_and_counts_all_of_it() {
    for descriptor in [CONSOLE, STDERR] {
        let (wasi, mut fake) = machine(&[]);
        let near_end = fake.past_the_end() - 2;
        fake.put(near_end, b"xy");
        fake.put_words(TABLE, &[near_end, 3, fake.past_the_end() + 7, 5]);
        wasi.fd_write(&mut fake, descriptor, TABLE, 2, OUT).unwrap();
        assert_eq!(fake.word(OUT), 8);
        let delivered = if descriptor == CONSOLE { fake.console.concat() } else { fake.stderr.clone() };
        assert_eq!(delivered, b"xy");
    }
}

#[test]
fn stops_at_the_first_sink_that_fails_and_reports_no_count() {
    for descriptor in [CONSOLE, STDERR] {
        let (wasi, mut fake) = machine(&[]);
        fake.put(DATA, b"abcdef");
        fake.put_words(TABLE, &[DATA, 3, DATA + 3, 3]);
        fake.host.failing = true;
        let error = wasi.fd_write(&mut fake, descriptor, TABLE, 2, OUT).unwrap_err();
        assert_eq!(error, WasiError::ImportFailed);
        let delivered = if descriptor == CONSOLE { fake.console.len() } else { fake.stderr.len() / 3 };
        assert_eq!(delivered, 1);
        assert_eq!(fake.word(OUT), 0);
    }
}

#[test]
fn reads_the_whole_table_before_any_buffer_is_filled() {
    let (wasi, mut fake) = machine(&[]);
    fake.stdin = vec![0x11; 64];
    let second = TABLE + 8;
    fake.put_words(TABLE, &[second, 8, DATA, 8]);
    wasi.fd_read(&mut fake, STDIN, TABLE, 2, OUT).unwrap();
    assert_eq!(fake.word(OUT), 16);
    assert_eq!(fake.get(second, 8), [0x11; 8]);
    assert_eq!(fake.get(DATA, 8), [0x11; 8]);
}

#[test]
fn reads_a_table_longer_than_one_batch_whole() {
    let (wasi, mut fake) = machine(&[]);
    let entries = 40_u32;
    fake.stdin = vec![0x22; 4];
    let late_entry = TABLE + 8 * 33;
    let mut words: Vec<u32> = (0..entries).flat_map(|index| [DATA + 0x100 + index, 0]).collect();
    words[0] = late_entry;
    words[1] = 4;
    fake.put_words(TABLE, &words);
    wasi.fd_read(&mut fake, STDIN, TABLE, entries, OUT).unwrap();
    assert_eq!(fake.word(OUT), 4);
    assert_eq!(fake.get(late_entry, 4), [0x22; 4]);
}

#[test]
fn refuses_more_iovecs_than_the_limit_and_takes_exactly_the_limit() {
    let (wasi, mut fake) = machine(&[]);
    fake.put(TABLE, &vec![0; usize::try_from(MAX_IOVECS * 8).unwrap()]);
    wasi.fd_write(&mut fake, CONSOLE, TABLE, MAX_IOVECS, OUT).unwrap();
    assert_eq!(fake.word(OUT), 0);
    let error = wasi.fd_write(&mut fake, CONSOLE, TABLE, MAX_IOVECS + 1, OUT).unwrap_err();
    assert_eq!(error, WasiError::InvalidArgument);
    let error = wasi.fd_read(&mut fake, STDIN, TABLE, u32::MAX, OUT).unwrap_err();
    assert_eq!(error, WasiError::InvalidArgument);
}

#[test]
fn fails_a_console_read_that_could_not_ask_for_input_instead_of_asking_to_retry() {
    let (wasi, mut fake) = machine(&[]);
    fake.stdin = b"hello".to_vec();
    fake.put_words(TABLE, &[DATA, 4]);
    fake.host.failing = true;
    assert_eq!(wasi.fd_read(&mut fake, STDIN, TABLE, 1, OUT).unwrap_err(), WasiError::ImportFailed);
    assert_eq!(fake.word(OUT), 0);
}

#[test]
fn keeps_the_position_of_the_buffers_filled_before_a_file_read_failed() {
    let (wasi, mut fake) = machine(&[("initrd", b"0123456789")]);
    let file = open(&wasi, &mut fake, "initrd");
    fake.put_words(TABLE, &[DATA, 4]);
    fake.host.failing = true;
    assert_eq!(wasi.fd_read(&mut fake, file, TABLE, 1, OUT).unwrap_err(), WasiError::ImportFailed);
    fake.host.failing = false;
    wasi.fd_read(&mut fake, file, TABLE, 1, OUT).unwrap();
    assert_eq!(fake.get(DATA, 4), b"0123");
}

#[test]
fn refuses_a_count_pointer_that_does_not_exist() {
    let (wasi, mut fake) = machine(&[]);
    let beyond = fake.past_the_end();
    assert_eq!(wasi.fd_write(&mut fake, CONSOLE, TABLE, 0, beyond).unwrap_err().errno(), Errno::Fault);
}

#[test]
fn reads_console_input_until_a_buffer_is_not_filled() {
    let (wasi, mut fake) = machine(&[]);
    fake.stdin = b"hello".to_vec();
    fake.put_words(TABLE, &[DATA, 3, DATA + 8, 4, DATA + 16, 4]);
    wasi.fd_read(&mut fake, STDIN, TABLE, 3, OUT).unwrap();
    assert_eq!(fake.word(OUT), 5);
    assert_eq!(fake.get(DATA, 3), b"hel");
    assert_eq!(fake.get(DATA + 8, 2), b"lo");
    assert_eq!(fake.get(DATA + 16, 4), [0; 4]);
}

#[test]
fn tells_the_kernel_to_try_again_when_no_console_input_is_queued() {
    let (wasi, mut fake) = machine(&[]);
    fake.put_words(TABLE, &[DATA, 4]);
    assert_eq!(wasi.fd_read(&mut fake, STDIN, TABLE, 1, OUT).unwrap_err(), WasiError::WouldBlock);
    assert_eq!(fake.word(OUT), 0);
    wasi.fd_read(&mut fake, STDIN, TABLE, 0, OUT).unwrap();
    assert_eq!(fake.word(OUT), 0);
}

#[test]
fn walks_a_file_to_its_end_and_then_reads_nothing() {
    let (wasi, mut fake) = machine(&[("initrd", b"0123456789")]);
    let file = open(&wasi, &mut fake, "initrd");
    fake.put_words(TABLE, &[DATA, 4, DATA + 8, 4]);
    wasi.fd_read(&mut fake, file, TABLE, 2, OUT).unwrap();
    assert_eq!(
        (fake.word(OUT), fake.get(DATA, 4), fake.get(DATA + 8, 4)),
        (8, b"0123".to_vec(), b"4567".to_vec())
    );
    wasi.fd_read(&mut fake, file, TABLE, 2, OUT).unwrap();
    assert_eq!((fake.word(OUT), fake.get(DATA, 4)), (2, b"8923".to_vec()));
    wasi.fd_read(&mut fake, file, TABLE, 2, OUT).unwrap();
    assert_eq!(fake.word(OUT), 0);
}

#[test]
fn keeps_the_position_the_file_reached_before_a_bad_buffer() {
    let (wasi, mut fake) = machine(&[("initrd", b"0123456789")]);
    let file = open(&wasi, &mut fake, "initrd");
    let near_end = fake.past_the_end() - 1;
    fake.put_words(TABLE, &[DATA, 4, near_end, 4]);
    assert_eq!(wasi.fd_read(&mut fake, file, TABLE, 2, OUT).unwrap_err().errno(), Errno::Fault);
    fake.put_words(TABLE, &[DATA, 4]);
    wasi.fd_read(&mut fake, file, TABLE, 1, OUT).unwrap();
    assert_eq!(fake.get(DATA, 4), b"4567");
}

#[test]
fn reads_an_empty_file_as_nothing_without_asking_for_input() {
    let (wasi, mut fake) = machine(&[("empty", b"")]);
    let file = open(&wasi, &mut fake, "empty");
    fake.put_words(TABLE, &[DATA, 4]);
    wasi.fd_read(&mut fake, file, TABLE, 1, OUT).unwrap();
    assert_eq!(fake.word(OUT), 0);
}

#[test]
fn reads_only_from_the_console_and_from_files() {
    let (wasi, mut fake) = machine(&[]);
    for descriptor in [CONSOLE, STDERR, 3, 99] {
        assert_eq!(wasi.fd_read(&mut fake, descriptor, TABLE, 0, OUT).unwrap_err(), WasiError::BadDescriptor);
    }
}

#[test]
fn refuses_a_read_buffer_beyond_memory_before_taking_input() {
    let (wasi, mut fake) = machine(&[]);
    fake.stdin = b"hello".to_vec();
    fake.put_words(TABLE, &[fake.past_the_end() - 2, 4]);
    assert_eq!(wasi.fd_read(&mut fake, STDIN, TABLE, 1, OUT).unwrap_err().errno(), Errno::Fault);
    assert_eq!(fake.stdin, b"hello");
}
