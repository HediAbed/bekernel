use device_wasi::{SetupError, Wasi};

use crate::support::{TABLE, setup_bytes};

#[test]
fn refuses_a_setup_cut_in_any_place() {
    let whole = setup_bytes(&[b"vmlinux\0", b"root=/dev/vda\0"], &[("initrd", 100), ("etc/conf", 5)]);
    for length in 0..whole.len() {
        assert_eq!(Wasi::from_setup(&whole[..length]).unwrap_err(), SetupError::Truncated, "{length}");
    }
    assert!(Wasi::from_setup(&whole).is_ok());
}

#[test]
fn starts_with_the_console_and_the_root_directory_open() {
    let wasi = Wasi::from_setup(&setup_bytes(&[], &[])).unwrap();
    let words: Vec<u32> = wasi
        .describe_descriptors()
        .as_chunks::<20>()
        .0
        .iter()
        .map(|record| u32::from_le_bytes(record[..4].try_into().unwrap()))
        .collect();
    assert_eq!(words, [0, 1, 2, 3]);
}

#[test]
fn reports_descriptor_kinds_and_file_positions() {
    let (wasi, mut fake) = crate::support::machine(&[("initrd", b"0123456789")]);
    fake.put(TABLE + 64, b"initrd");
    wasi.path_open(&mut fake, 3, TABLE + 64, 6, 0, 0x200).unwrap();
    fake.put_words(TABLE, &[0x1000, 4]);
    wasi.fd_read(&mut fake, 4, TABLE, 1, 0x210).unwrap();
    let records = wasi.describe_descriptors();
    let last = &records[records.len() - 20..];
    assert_eq!(u32::from_le_bytes(last[..4].try_into().unwrap()), 4);
    assert_eq!(u32::from_le_bytes(last[4..8].try_into().unwrap()), 4);
    assert_eq!(u64::from_le_bytes(last[12..20].try_into().unwrap()), 4);
}

#[test]
fn a_setup_that_was_encoded_names_its_arguments_with_a_terminator_and_lists_its_files() {
    let encoded = device_wasi::encode_setup(&["vmlinux", "root=/dev/vda"], &[("initrd", 100)]);
    assert_eq!(encoded, setup_bytes(&[b"vmlinux\0", b"root=/dev/vda\0"], &[("initrd", 100)]));
    let wasi = Wasi::from_setup(&encoded).unwrap();
    let mut fake = crate::support::Fake::new();
    wasi.args_sizes_get(&mut fake, 0x100, 0x104).unwrap();
    assert_eq!((fake.word(0x100), fake.word(0x104)), (2, 8 + 14));
}
