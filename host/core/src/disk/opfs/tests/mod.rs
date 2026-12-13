use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::disk::header::{HEADER_SLOT_BYTES, encode_slot, slot_offset};
use crate::disk::kwsparse::decode;
use crate::disk::segment::Segment;
use crate::platform::FileErrorKind;
use crate::tests::{DIRECTORY, Fake, finished, start};

const EXTENT: u64 = 8192;
const SIZE: u64 = 4 * EXTENT;
const NAME: &str = "kwdisk:test";
const GUEST_BYTES: usize = 1 << 16;
const SOURCE: u64 = 100;
const TARGET: u64 = 30000;

fn header(complete: bool) -> OpfsHeader {
    OpfsHeader {
        v: 1,
        seq: 1,
        identity: "test-v1 size=32768 bs=4096".to_owned(),
        size: SIZE,
        extent: EXTENT,
        uid: "00".repeat(16),
        generation: 0,
        complete,
        origin: Some("template".to_owned()),
        from: None,
        created: Some(1),
        updated: Some(2),
    }
}

fn seed(fake: &Fake, complete: bool) {
    let mut meta = vec![0; HEADER_SLOT_BYTES * 2];
    let slot = encode_slot(&header(complete)).unwrap();
    let at = usize::try_from(slot_offset(1)).unwrap();
    meta[at..at + slot.len()].copy_from_slice(&slot);
    fake.put_file("meta", meta);
}

fn sink() -> (ErrorSink, Rc<RefCell<Vec<String>>>) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let target = Rc::clone(&seen);
    (Rc::new(move |error: &DiskError| target.borrow_mut().push(format!("{}: {error}", error.name()))), seen)
}

fn options(on_error: ErrorSink) -> OpfsOptions {
    OpfsOptions::new(NAME, on_error)
}

fn opened(fake: &Rc<Fake>, complete: bool) -> (Env, OpfsDisk, Rc<RefCell<Vec<String>>>) {
    reopened(fake, &fake.env(), complete)
}

fn reopened(fake: &Rc<Fake>, env: &Env, complete: bool) -> (Env, OpfsDisk, Rc<RefCell<Vec<String>>>) {
    seed(fake, complete);
    let env = env.clone();
    let (on_error, seen) = sink();
    let disk = finished(&env, {
        let env = env.clone();
        async move { OpfsDisk::open(&env, DIRECTORY, options(on_error)).await.unwrap() }
    });
    (env, disk, seen)
}

fn pattern(length: usize, seed: u8) -> Vec<u8> {
    (0..length).map(|index| u8::try_from(index % 251).unwrap().wrapping_add(seed)).collect()
}

fn segment(address: u64, length: usize) -> [Segment; 1] {
    [Segment { address, length }]
}

fn write_guest(fake: &Fake, address: u64, bytes: &[u8]) {
    fake.guest.borrow_mut()[usize::try_from(address).unwrap()..][..bytes.len()].copy_from_slice(bytes);
}

fn guest_bytes(fake: &Fake, address: u64, length: usize) -> Vec<u8> {
    fake.guest.borrow()[usize::try_from(address).unwrap()..][..length].to_vec()
}

#[test]
fn what_is_written_across_an_extent_boundary_is_read_back_and_lands_in_both_files() {
    let fake = Fake::new(GUEST_BYTES);
    let (env, disk, _) = opened(&fake, true);
    let data = pattern(3000, 3);
    write_guest(&fake, SOURCE, &data);
    let writer = disk.clone();
    finished(&env, async move { writer.write(7000, &segment(SOURCE, 3000)).await.unwrap() });
    assert_eq!(fake.file("e0").unwrap()[7000..], data[..1192]);
    assert_eq!(fake.file("e1").unwrap()[..1808], data[1192..]);
    let reader = disk.clone();
    finished(&env, async move { reader.read(7000, &segment(TARGET, 3000)).await.unwrap() });
    assert_eq!(guest_bytes(&fake, TARGET, 3000), data);
}

#[test]
fn a_request_with_several_segments_fills_them_in_order() {
    let fake = Fake::new(GUEST_BYTES);
    fake.put_file("e0", pattern(100, 0));
    let (env, disk, _) = opened(&fake, true);
    let segments = [Segment { address: TARGET, length: 10 }, Segment { address: TARGET + 500, length: 20 }];
    let reader = disk.clone();
    finished(&env, async move { reader.read(5, &segments).await.unwrap() });
    assert_eq!(guest_bytes(&fake, TARGET, 10), pattern(100, 0)[5..15]);
    assert_eq!(guest_bytes(&fake, TARGET + 500, 20), pattern(100, 0)[15..35]);
}

#[test]
fn reading_what_was_never_written_gives_zeros_and_opens_no_file() {
    let fake = Fake::new(GUEST_BYTES);
    let (env, disk, _) = opened(&fake, true);
    write_guest(&fake, TARGET, &[0xff; 64]);
    let opens = fake.opens.get();
    finished(&env, async move { disk.read(EXTENT, &segment(TARGET, 64)).await.unwrap() });
    assert_eq!(guest_bytes(&fake, TARGET, 64), [0; 64]);
    assert_eq!(fake.opens.get(), opens);
}

#[test]
fn a_file_shorter_than_the_request_is_read_and_the_rest_is_zero() {
    let fake = Fake::new(GUEST_BYTES);
    fake.put_file("e0", vec![7; 10]);
    let (env, disk, _) = opened(&fake, true);
    write_guest(&fake, TARGET, &[0xff; 20]);
    finished(&env, async move { disk.read(0, &segment(TARGET, 20)).await.unwrap() });
    let mut expected = vec![7; 10];
    expected.resize(20, 0);
    assert_eq!(guest_bytes(&fake, TARGET, 20), expected);
}

#[test]
fn a_whole_extent_of_zeroes_removes_its_file_and_part_of_one_zeroes_those_bytes() {
    let fake = Fake::new(GUEST_BYTES);
    fake.put_file("e0", vec![5; 100]);
    fake.put_file("e2", vec![9; 8192]);
    let (env, disk, _) = opened(&fake, true);
    finished(&env, async move {
        disk.write_zeroes(0, EXTENT).await.unwrap();
        disk.write_zeroes(2 * EXTENT + 10, 20).await.unwrap();
        disk.write_zeroes(3 * EXTENT, EXTENT).await.unwrap();
    });
    assert_eq!(fake.file("e0"), None);
    assert_eq!(*fake.removals.borrow(), ["e0"]);
    let kept = fake.file("e2").unwrap();
    assert_eq!((kept[9], kept[10], kept[29], kept[30]), (9, 0, 0, 9));
    assert_eq!(fake.file("e3"), None);
}

#[test]
fn work_that_needs_no_waiting_finishes_in_the_call_that_started_it() {
    let fake = Fake::new(GUEST_BYTES);
    let (env, disk, _) = opened(&fake, true);
    write_guest(&fake, SOURCE, &[1; 16]);
    let first = disk.clone();
    finished(&env, async move { first.write(0, &segment(SOURCE, 16)).await.unwrap() });
    fake.hold.set(true);
    let second = disk.clone();
    let written = start(&env, async move {
        second.write(16, &segment(SOURCE, 16)).await.unwrap();
        disk.read(0, &segment(TARGET, 32)).await.unwrap();
    });
    assert!(!written.is_pending());
}

#[test]
fn work_that_must_open_a_file_waits_for_the_open_and_then_finishes() {
    let fake = Fake::new(GUEST_BYTES);
    let (env, disk, _) = opened(&fake, true);
    fake.hold.set(true);
    write_guest(&fake, SOURCE, &[3; 8]);
    let written = start(&env, async move { disk.write(0, &segment(SOURCE, 8)).await.unwrap() });
    assert!(written.is_pending());
    fake.release_held();
    env.executor.run();
    assert!(!written.is_pending());
    assert_eq!(fake.file("e0").unwrap(), [3; 8]);
}

#[test]
fn requests_on_one_extent_are_applied_in_the_order_they_were_made() {
    let fake = Fake::new(GUEST_BYTES);
    let (env, disk, _) = opened(&fake, true);
    fake.hold.set(true);
    write_guest(&fake, SOURCE, &[1; 4]);
    write_guest(&fake, SOURCE + 100, &[2; 4]);
    let (first, second, third) = (disk.clone(), disk.clone(), disk.clone());
    let one = start(&env, async move { first.write(0, &segment(SOURCE, 4)).await.unwrap() });
    let two = start(&env, async move { second.write(2, &segment(SOURCE + 100, 4)).await.unwrap() });
    let three = start(&env, async move { third.read(0, &segment(TARGET, 6)).await.unwrap() });
    for _ in 0..3 {
        fake.release_held();
        env.executor.run();
    }
    assert!(!one.is_pending() && !two.is_pending() && !three.is_pending());
    assert_eq!(guest_bytes(&fake, TARGET, 6), [1, 1, 2, 2, 2, 2]);
}

#[test]
fn a_flush_waits_for_what_was_asked_before_it_and_counts_flushes() {
    let fake = Fake::new(GUEST_BYTES);
    let (env, disk, _) = opened(&fake, true);
    fake.hold.set(true);
    let (writer, flusher, watcher) = (disk.clone(), disk.clone(), disk.clone());
    let mark = disk.flushes_started();
    let write = start(&env, async move { writer.write(0, &segment(SOURCE, 8)).await.unwrap() });
    let flush = start(&env, async move { flusher.flush().await.unwrap() });
    let waiting = start(&env, async move { watcher.when_flushed(mark).await });
    assert!(flush.is_pending() && waiting.is_pending());
    assert!(fake.flushes.borrow().is_empty());
    fake.release_held();
    env.executor.run();
    assert!(!write.is_pending() && !flush.is_pending() && !waiting.is_pending());
    assert_eq!(*fake.flushes.borrow(), ["e0"]);
    assert_eq!(disk.flushes_started(), mark + 1);
}

#[test]
fn a_flush_writes_out_only_the_extents_that_changed_since_the_last_one() {
    let fake = Fake::new(GUEST_BYTES);
    let (env, disk, _) = opened(&fake, true);
    let worker = disk.clone();
    finished(&env, async move {
        worker.write(0, &segment(SOURCE, 8)).await.unwrap();
        worker.flush().await.unwrap();
        worker.flush().await.unwrap();
        worker.write(EXTENT, &segment(SOURCE, 8)).await.unwrap();
        worker.flush().await.unwrap();
    });
    assert_eq!(*fake.flushes.borrow(), ["e0", "e1"]);
}

#[test]
fn beyond_the_open_file_limit_the_oldest_file_is_flushed_and_closed_and_stays_readable() {
    let fake = Fake::new(GUEST_BYTES);
    seed(&fake, true);
    let env = fake.env();
    let (on_error, _) = sink();
    let mut limited = options(on_error);
    limited.max_open = 2;
    let disk = finished(&env, {
        let env = env.clone();
        async move { OpfsDisk::open(&env, DIRECTORY, limited).await.unwrap() }
    });
    write_guest(&fake, SOURCE, &[4; 8]);
    let worker = disk.clone();
    finished(&env, async move {
        for extent in 0..3 {
            worker.write(extent * EXTENT, &segment(SOURCE, 8)).await.unwrap();
        }
    });
    assert_eq!(*fake.closes.borrow(), ["e0"]);
    assert_eq!(*fake.flushes.borrow(), ["e0"]);
    finished(&env, async move { disk.read(0, &segment(TARGET, 8)).await.unwrap() });
    assert_eq!(guest_bytes(&fake, TARGET, 8), [4; 8]);
}

#[test]
fn a_disk_open_elsewhere_is_waited_for_and_then_opened() {
    let fake = Fake::new(GUEST_BYTES);
    seed(&fake, true);
    fake.busy.borrow_mut().insert("meta".to_owned());
    let env = fake.env();
    let (on_error, _) = sink();
    let opening = start(&env, {
        let env = env.clone();
        async move { OpfsDisk::open(&env, DIRECTORY, options(on_error)).await.is_ok() }
    });
    assert!(opening.is_pending());
    fake.advance(300);
    env.executor.run();
    assert!(opening.is_pending());
    fake.busy.borrow_mut().clear();
    fake.advance(100);
    env.executor.run();
    assert_eq!(opening.take(), Some(true));
}

#[test]
fn a_disk_that_stays_open_elsewhere_is_given_up_after_the_wait_with_the_name_of_the_disk() {
    let fake = Fake::new(GUEST_BYTES);
    seed(&fake, true);
    fake.busy.borrow_mut().insert("meta".to_owned());
    let env = fake.env();
    let (on_error, _) = sink();
    let opening = start(&env, {
        let env = env.clone();
        async move {
            OpfsDisk::open(&env, DIRECTORY, options(on_error))
                .await
                .err()
                .map(|error| (error.name().to_owned(), error.to_string()))
        }
    });
    for _ in 0..=DEFAULT_WAIT_MS / RETRY_DELAY_MS {
        fake.advance(RETRY_DELAY_MS);
        env.executor.run();
    }
    let (name, message) = opening.take().unwrap().unwrap();
    assert_eq!(name, "DiskInUseError");
    assert_eq!(message, "kwdisk:test is in use (open in another tab or worker)");
}

#[test]
fn a_disk_that_was_never_formatted_refuses_requests_until_it_is_formatted() {
    let fake = Fake::new(GUEST_BYTES);
    let (env, disk, _) = opened(&fake, false);
    assert!(!disk.is_complete());
    let probe = disk.clone();
    let refused =
        finished(&env, async move { probe.read(0, &segment(TARGET, 8)).await.unwrap_err().to_string() });
    assert_eq!(refused, "kwdisk:test: not formatted");
}

#[test]
fn a_format_from_a_template_writes_its_blocks_skips_zero_blocks_and_completes_the_header() {
    let fake = Fake::new(GUEST_BYTES);
    fake.put_file("e9", vec![1; 4]);
    let (env, disk, _) = opened(&fake, false);
    let mut template = b"KWSPARS1".to_vec();
    template.extend_from_slice(&(3 * 4096_u64).to_le_bytes());
    template.extend_from_slice(&4096_u32.to_le_bytes());
    template.extend_from_slice(&3_u32.to_le_bytes());
    for block in [0_u64, 1, 2] {
        template.extend_from_slice(&block.to_le_bytes());
    }
    template.extend(vec![5; 4096]);
    template.extend(vec![0; 4096]);
    template.extend(vec![6; 4096]);
    let image = decode(template).unwrap();
    let formatting = disk.clone();
    finished(&env, async move {
        formatting.format("test-v1 size=32768 bs=4096", SIZE, Some(&image), "template").await.unwrap();
    });
    assert!(disk.is_complete() && disk.is_persistent());
    assert_eq!(disk.size(), SIZE);
    assert_eq!(disk.identity().as_deref(), Some("test-v1 size=32768 bs=4096"));
    assert_eq!(fake.file("e9"), None);
    let extent = fake.file("e0").unwrap();
    assert_eq!((extent[0], extent[4095], extent[4096], extent[8191]), (5, 5, 0, 0));
    assert_eq!(fake.file("e1"), None);
    let saved = decode_header(&fake.file("meta").unwrap()).unwrap();
    assert!(saved.complete && saved.seq > 1);
    assert_eq!(saved.uid.len(), 32);
    assert_eq!(saved.origin.as_deref(), Some("template"));
}

#[test]
fn growing_writes_the_next_header_slot_and_a_disk_never_shrinks() {
    let fake = Fake::new(GUEST_BYTES);
    let (_, disk, _) = opened(&fake, true);
    disk.grow(2 * SIZE, "test-v1 size=65536 bs=4096").unwrap();
    assert_eq!(disk.size(), 2 * SIZE);
    let saved = decode_header(&fake.file("meta").unwrap()).unwrap();
    assert_eq!((saved.seq, saved.size, saved.identity.as_str()), (2, 2 * SIZE, "test-v1 size=65536 bs=4096"));
    assert_eq!(
        disk.grow(SIZE, "x").unwrap_err().to_string(),
        format!("{NAME}: the size of a disk cannot be reduced ({} to {SIZE} bytes)", 2 * SIZE)
    );
    assert_eq!(
        disk.grow(2 * SIZE + 1, "x").unwrap_err().to_string(),
        format!("{NAME}: bad size {}", 2 * SIZE + 1)
    );
}

#[test]
fn a_failing_write_fails_the_request_and_is_logged_and_reported_once() {
    let fake = Fake::new(GUEST_BYTES);
    let (env, disk, seen) = opened(&fake, true);
    fake.fail_writes.set(true);
    let failed =
        finished(&env, async move { disk.write(0, &segment(SOURCE, 8)).await.unwrap_err().to_string() });
    assert_eq!(failed, "the disk is full");
    assert_eq!(*seen.borrow(), ["QuotaExceededError: the disk is full"]);
    assert!(fake.log_text().contains("[host] kwdisk:test: QuotaExceededError: the disk is full"));
}

#[test]
fn a_write_the_file_took_only_in_part_is_an_error() {
    let fake = Fake::new(GUEST_BYTES);
    let (env, disk, _) = opened(&fake, true);
    fake.short_writes.set(true);
    let failed =
        finished(&env, async move { disk.write(0, &segment(SOURCE, 8)).await.unwrap_err().to_string() });
    assert_eq!(failed, "kwdisk:test: short write to extent 0 (7 of 8 bytes)");
}

#[test]
fn closing_flushes_what_changed_detaches_the_disk_and_refuses_later_requests() {
    let fake = Fake::new(GUEST_BYTES);
    let (env, disk, _) = opened(&fake, true);
    let writer = disk.clone();
    finished(&env, async move { writer.write(0, &segment(SOURCE, 8)).await.unwrap() });
    disk.close();
    assert_eq!(*fake.flushes.borrow(), ["e0"]);
    assert!(
        fake.closes.borrow().contains(&"e0".to_owned()) && fake.closes.borrow().contains(&"meta".to_owned())
    );
    assert!(!disk.is_persistent());
    let refused =
        finished(&env, async move { disk.read(0, &segment(TARGET, 8)).await.unwrap_err().to_string() });
    assert_eq!(refused, "kwdisk:test: detached");
    assert_eq!(fake.open_count(), 0);
}

#[test]
fn a_saved_disk_keeps_its_size_and_identity_when_opened_again() {
    let fake = Fake::new(GUEST_BYTES);
    let (_, disk, _) = opened(&fake, true);
    assert_eq!((disk.size(), disk.is_complete()), (SIZE, true));
    assert_eq!(disk.identity().as_deref(), Some("test-v1 size=32768 bs=4096"));
    assert_eq!(disk.header().unwrap().extent, EXTENT);
}

#[test]
fn only_files_named_like_extents_count_as_present() {
    assert_eq!(extent_number("e0"), Some(0));
    assert_eq!(extent_number("e2047"), Some(2047));
    for name in ["meta", "e", "e1a", "x1", "e-1", ""] {
        assert_eq!(extent_number(name), None, "{name}");
    }
    let in_use = FileError {
        kind: FileErrorKind::InUse,
        name: "NoModificationAllowedError".to_owned(),
        message: "m".to_owned(),
    };
    assert_eq!(disk_error(in_use, "e3").to_string(), "e3: open elsewhere");
}
