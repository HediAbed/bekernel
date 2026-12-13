use device_wasi::{Errno, WasiError};

use crate::support::{DATA, Fake, OUT, TABLE, wasi};

#[test]
fn reports_the_count_and_the_total_size_with_the_terminators() {
    let wasi = wasi(&[b"vmlinux\0", b"root=/dev/vda\0"], &[]);
    let mut fake = Fake::new();
    wasi.args_sizes_get(&mut fake, OUT, OUT + 4).unwrap();
    assert_eq!(fake.word(OUT), 2);
    assert_eq!(fake.word(OUT + 4), 8 + 14);
}

#[test]
fn lays_the_arguments_out_back_to_back_behind_a_pointer_table() {
    let wasi = wasi(&[b"ab\0", b"\0", b"cde\0"], &[]);
    let mut fake = Fake::new();
    wasi.args_get(&mut fake, TABLE, DATA).unwrap();
    assert_eq!([fake.word(TABLE), fake.word(TABLE + 4), fake.word(TABLE + 8)], [DATA, DATA + 3, DATA + 4]);
    assert_eq!(fake.get(DATA, 8), b"ab\0\0cde\0");
}

#[test]
fn refuses_a_block_that_does_not_fit_and_keeps_what_was_written_before() {
    let wasi = wasi(&[b"ab\0", b"cdef\0"], &[]);
    let mut fake = Fake::new();
    let block = fake.past_the_end() - 4;
    let error = wasi.args_get(&mut fake, TABLE, block).unwrap_err();
    assert_eq!(error.errno(), Errno::Fault);
    assert!(matches!(error, WasiError::Guest(_)));
    assert_eq!(fake.get(block, 3), b"ab\0");
}

#[test]
fn refuses_a_block_whose_address_does_not_fit_in_a_pointer() {
    let wasi = wasi(&[b"ab\0"], &[]);
    let mut fake = Fake::new();
    assert_eq!(wasi.args_get(&mut fake, TABLE, u32::MAX).unwrap_err().errno(), Errno::Fault);
}

#[test]
fn reports_nothing_for_a_kernel_without_arguments() {
    let wasi = wasi(&[], &[]);
    let mut fake = Fake::new();
    wasi.args_get(&mut fake, u32::MAX, u32::MAX).unwrap();
    wasi.args_sizes_get(&mut fake, OUT, OUT + 4).unwrap();
    assert_eq!([fake.word(OUT), fake.word(OUT + 4)], [0, 0]);
}
