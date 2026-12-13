use device_wasi::{Errno, MAX_OPEN_FILES, MAX_PATH_BYTES, Wasi, WasiError};

use crate::support::{DATA, Fake, OUT, machine, open};

const ROOT: u32 = 3;
const CREATE: u32 = 1;
const DIRECTORY: u32 = 2;
const TRUNCATE: u32 = 8;
const FILE_SLOT: u32 = 0x400;

fn opened(wasi: &Wasi, fake: &mut Fake, path: &[u8], flags: u32) -> Result<u32, WasiError> {
    fake.put(DATA + 0x800, path);
    let length = u32::try_from(path.len()).unwrap();
    wasi.path_open(fake, ROOT, DATA + 0x800, length, flags, OUT)?;
    Ok(fake.word(OUT))
}

fn max_path() -> u32 {
    u32::try_from(MAX_PATH_BYTES).unwrap()
}

fn descriptor_count(wasi: &Wasi) -> usize {
    wasi.describe_descriptors().len() / 20
}

#[test]
fn finds_a_file_by_its_name_whatever_leading_roots_the_path_has() {
    let (wasi, mut fake) = machine(&[("initrd", b"x"), ("etc/passwd", b"y")]);
    for path in [
        "initrd",
        "/initrd",
        "./initrd",
        "//./initrd",
        ".//initrd",
        "././/initrd",
        "etc/passwd",
        "\u{feff}initrd",
    ] {
        assert!(opened(&wasi, &mut fake, path.as_bytes(), 0).is_ok(), "{path:?}");
    }
    for path in
        ["../initrd", ". /initrd", "initrd/", "missing", "\u{feff}\u{feff}initrd", "", "/", "dir/../initrd"]
    {
        assert_eq!(opened(&wasi, &mut fake, path.as_bytes(), 0), Err(WasiError::NoEntry), "{path:?}");
    }
}

#[test]
fn names_the_root_through_an_empty_file_name_when_there_is_one() {
    let (wasi, mut fake) = machine(&[("", b"x")]);
    assert!(opened(&wasi, &mut fake, b"/", 0).is_ok());
    assert!(opened(&wasi, &mut fake, b"", 0).is_ok());
}

#[test]
fn decodes_a_malformed_path_to_replacement_characters_as_a_browser_would() {
    let (wasi, mut fake) = machine(&[("\u{fffd}x", b"x")]);
    assert!(opened(&wasi, &mut fake, &[0xff, b'x'], 0).is_ok());
    assert_eq!(opened(&wasi, &mut fake, &[0xff], 0), Err(WasiError::NoEntry));
}

#[test]
fn answers_in_the_order_the_upstream_host_checks() {
    let (wasi, mut fake) = machine(&[("initrd", b"x")]);
    let mut open_at = |wasi: &Wasi, directory: u32, path_length: u32, flags: u32| {
        wasi.path_open(&mut fake, directory, DATA, path_length, flags, OUT).unwrap_err()
    };
    assert_eq!(open_at(&wasi, 99, max_path() + 1, CREATE), WasiError::BadDescriptor);
    assert_eq!(open_at(&wasi, 1, max_path() + 1, CREATE), WasiError::NotDirectory);
    assert_eq!(open_at(&wasi, ROOT, max_path() + 1, CREATE), WasiError::ReadOnly);
    assert_eq!(open_at(&wasi, ROOT, max_path() + 1, TRUNCATE), WasiError::ReadOnly);
    assert_eq!(open_at(&wasi, ROOT, max_path(), 0), WasiError::NoEntry);
    assert_eq!(open_at(&wasi, ROOT, max_path() + 1, 0), WasiError::NameTooLong);
    assert_eq!(open_at(&wasi, ROOT, u32::MAX, 0), WasiError::NoEntry);
}

#[test]
fn refuses_to_open_a_file_as_a_directory_and_a_missing_one_as_missing() {
    let (wasi, mut fake) = machine(&[("initrd", b"x")]);
    assert_eq!(opened(&wasi, &mut fake, b"initrd", DIRECTORY), Err(WasiError::NotDirectory));
    assert_eq!(opened(&wasi, &mut fake, b"missing", DIRECTORY), Err(WasiError::NoEntry));
    assert_eq!(descriptor_count(&wasi), 4);
}

#[test]
fn hands_out_the_lowest_free_descriptor_again_after_a_close() {
    let (wasi, mut fake) = machine(&[("initrd", b"x")]);
    let numbers: Vec<u32> = (0..3).map(|_| open(&wasi, &mut fake, "initrd")).collect();
    assert_eq!(numbers, [4, 5, 6]);
    wasi.fd_close(5).unwrap();
    wasi.fd_close(4).unwrap();
    assert_eq!(open(&wasi, &mut fake, "initrd"), 4);
    assert_eq!(open(&wasi, &mut fake, "initrd"), 5);
    assert_eq!(open(&wasi, &mut fake, "initrd"), 7);
}

#[test]
fn closes_only_files_and_only_once() {
    let (wasi, mut fake) = machine(&[("initrd", b"x")]);
    let file = open(&wasi, &mut fake, "initrd");
    for descriptor in [0, 1, 2, ROOT, 99, u32::MAX] {
        assert_eq!(wasi.fd_close(descriptor), Err(WasiError::BadDescriptor), "{descriptor}");
    }
    assert_eq!(wasi.fd_close(file), Ok(()));
    assert_eq!(wasi.fd_close(file), Err(WasiError::BadDescriptor));
}

#[test]
fn opens_nothing_when_the_result_cannot_be_stored() {
    let (wasi, mut fake) = machine(&[("initrd", b"x")]);
    fake.put(DATA, b"initrd");
    let beyond = fake.past_the_end();
    assert_eq!(wasi.path_open(&mut fake, ROOT, DATA, 6, 0, beyond).unwrap_err().errno(), Errno::Fault);
    assert_eq!(descriptor_count(&wasi), 4);
    assert_eq!(open(&wasi, &mut fake, "initrd"), 4);
}

#[test]
fn reads_only_the_part_of_a_path_that_lies_in_memory_as_a_slice_does() {
    let (wasi, mut fake) = machine(&[("in", b"x")]);
    let near_end = fake.past_the_end() - 2;
    fake.put(near_end, b"in");
    wasi.path_open(&mut fake, ROOT, near_end, 6, 0, OUT).unwrap();
    let beyond = fake.past_the_end();
    assert_eq!(wasi.path_open(&mut fake, ROOT, beyond, 6, 0, OUT), Err(WasiError::NoEntry));
}

#[test]
fn counts_a_negative_path_pointer_and_length_from_the_end_of_memory_as_a_slice_does() {
    let (wasi, mut fake) = machine(&[("in", b"x"), ("", b"y")]);
    let end = fake.past_the_end();
    fake.put(end - 2, b"in");
    let minus_two = u32::MAX - 1;
    wasi.path_open(&mut fake, ROOT, minus_two, 2, 0, OUT).unwrap();
    assert_eq!(fake.word(OUT), 4);
    wasi.path_open(&mut fake, ROOT, minus_two, 0, 0, OUT).unwrap();
    assert_eq!(fake.word(OUT), 5);
    wasi.path_open(&mut fake, ROOT, end - 2, minus_two, 0, OUT).unwrap();
    assert_eq!(fake.word(OUT), 6);
}

#[test]
fn refuses_a_path_longer_than_the_limit_without_reading_it() {
    let (wasi, mut fake) = machine(&[("initrd", b"x")]);
    fake.put(DATA, &[0xff; 8]);
    let enormous = fake.past_the_end() - DATA - 1;
    assert_eq!(wasi.path_open(&mut fake, ROOT, DATA, enormous, 0, OUT), Err(WasiError::NameTooLong));
    assert_eq!(wasi.path_open(&mut fake, ROOT, DATA, max_path(), 0, OUT), Err(WasiError::NoEntry));
}

#[test]
fn refuses_a_path_whose_size_the_host_could_not_tell() {
    let (wasi, mut fake) = machine(&[("initrd", b"x")]);
    fake.put(DATA, b"initrd");
    fake.host.failing = true;
    assert_eq!(wasi.path_open(&mut fake, ROOT, DATA, 6, 0, OUT), Err(WasiError::ImportFailed));
    assert_eq!(descriptor_count(&wasi), 4);
}

#[test]
fn opens_no_more_files_than_the_limit_until_one_is_closed() {
    let (wasi, mut fake) = machine(&[("initrd", b"x")]);
    for _ in 0..MAX_OPEN_FILES {
        open(&wasi, &mut fake, "initrd");
    }
    fake.put(DATA + 0x800, b"initrd");
    let refused = wasi.path_open(&mut fake, ROOT, DATA + 0x800, 6, 0, OUT);
    assert_eq!(refused, Err(WasiError::TooManyOpenFiles));
    assert_eq!(descriptor_count(&wasi), 4 + MAX_OPEN_FILES);
    wasi.fd_close(7).unwrap();
    assert_eq!(open(&wasi, &mut fake, "initrd"), 7);
}

#[test]
fn describes_each_kind_of_descriptor() {
    let (wasi, mut fake) = machine(&[("initrd", b"0123456789")]);
    let file = open(&wasi, &mut fake, "initrd");
    let mut stat = |descriptor: u32| {
        fake.put(FILE_SLOT, &[0xaa; 64]);
        wasi.fd_filestat_get(&mut fake, descriptor, FILE_SLOT).unwrap();
        fake.get(FILE_SLOT, 64)
    };
    let expected = |kind: u8, size: u64| {
        let mut record = [0_u8; 64];
        record[16] = kind;
        record[24..32].copy_from_slice(&1_u64.to_le_bytes());
        record[32..40].copy_from_slice(&size.to_le_bytes());
        record.to_vec()
    };
    assert_eq!(stat(0), expected(2, 0));
    assert_eq!(stat(2), expected(2, 0));
    assert_eq!(stat(ROOT), expected(3, 0));
    assert_eq!(stat(file), expected(4, 10));
}

#[test]
fn refuses_to_describe_a_descriptor_that_is_not_open_or_into_nothing() {
    let (wasi, mut fake) = machine(&[]);
    assert_eq!(wasi.fd_filestat_get(&mut fake, 99, FILE_SLOT), Err(WasiError::BadDescriptor));
    let beyond = fake.past_the_end() - 8;
    assert_eq!(wasi.fd_filestat_get(&mut fake, 1, beyond).unwrap_err().errno(), Errno::Fault);
}

#[test]
fn announces_the_root_as_the_only_preopened_directory() {
    let (wasi, mut fake) = machine(&[]);
    wasi.fd_prestat_get(&mut fake, ROOT, FILE_SLOT).unwrap();
    assert_eq!(fake.get(FILE_SLOT, 8), [0, 0, 0, 0, 1, 0, 0, 0]);
    for descriptor in [0, 1, 2, 4, 99] {
        assert_eq!(wasi.fd_prestat_get(&mut fake, descriptor, FILE_SLOT), Err(WasiError::BadDescriptor));
    }
}

#[test]
fn names_the_root_up_to_the_room_the_kernel_offers() {
    let (wasi, mut fake) = machine(&[]);
    fake.put(FILE_SLOT, &[0xaa; 4]);
    wasi.fd_prestat_dir_name(&mut fake, ROOT, FILE_SLOT, 0).unwrap();
    assert_eq!(fake.get(FILE_SLOT, 2), [0xaa, 0xaa]);
    wasi.fd_prestat_dir_name(&mut fake, ROOT, FILE_SLOT, 10).unwrap();
    assert_eq!(fake.get(FILE_SLOT, 2), [b'/', 0xaa]);
    fake.put(FILE_SLOT, &[0xaa; 4]);
    wasi.fd_prestat_dir_name(&mut fake, ROOT, FILE_SLOT, u32::MAX).unwrap();
    assert_eq!(fake.get(FILE_SLOT, 2), [0xaa, 0xaa]);
    assert_eq!(wasi.fd_prestat_dir_name(&mut fake, 1, FILE_SLOT, 1), Err(WasiError::BadDescriptor));
}
