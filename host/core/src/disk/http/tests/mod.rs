use std::rc::Rc;

use super::*;
use crate::disk::segment::Segment;
use crate::platform::CacheMode;
use crate::tests::{Fake, finished, start};

const URL: &str = "http://host/image/layer.erofs";
#[expect(clippy::cast_possible_truncation)]
const CHUNK: usize = CHUNK_BYTES as usize;
const GUEST_BYTES: usize = 8 * 1024 * 1024;
const TARGET: u64 = 1 << 20;

fn content(chunks: usize) -> Vec<u8> {
    (0..chunks * CHUNK).map(|index| u8::try_from((index / 7 + index / CHUNK) % 251).unwrap()).collect()
}

fn served(chunks: usize) -> (Rc<Fake>, Env, HttpBase) {
    let fake = Fake::new(GUEST_BYTES);
    fake.serve(content(chunks));
    let env = fake.env();
    let base = finished(&env, {
        let env = env.clone();
        async move { open_base(&env, URL).await.unwrap() }
    });
    (fake, env, base)
}

fn read(env: &Env, base: &HttpBase, offset: u64, length: usize) -> Result<(), HttpError> {
    let base = base.clone();
    finished(env, async move { base.read(offset, &[Segment { address: TARGET, length }]).await })
}

fn guest(fake: &Fake, length: usize) -> Vec<u8> {
    fake.guest.borrow()[usize::try_from(TARGET).unwrap()..][..length].to_vec()
}

#[test]
fn opening_fetches_the_first_chunk_once_and_reads_inside_it_need_no_other_request() {
    let (fake, env, base) = served(3);
    assert_eq!(base.size(), 3 * CHUNK_BYTES);
    assert_eq!(fake.request_log(), [(0, CHUNK_BYTES - 1, CacheMode::ForceCache)]);
    read(&env, &base, 100, 50).unwrap();
    assert_eq!(guest(&fake, 50), content(3)[100..150]);
    assert_eq!(fake.requests.borrow().len(), 1);
}

#[test]
fn a_server_that_ignores_range_requests_is_refused_by_name() {
    let fake = Fake::new(GUEST_BYTES);
    fake.serve(content(2));
    fake.server.borrow_mut().ranges = false;
    let env = fake.env();
    let error = finished(&env, {
        let env = env.clone();
        async move { open_base(&env, URL).await.unwrap_err().to_string() }
    });
    assert_eq!(error, format!("{URL}: the server does not support Range requests"));
}

#[test]
fn a_read_across_a_chunk_boundary_gets_the_bytes_of_both_chunks() {
    let (fake, env, base) = served(4);
    read(&env, &base, CHUNK_BYTES - 10, 30).unwrap();
    assert_eq!(guest(&fake, 30), content(4)[CHUNK - 10..CHUNK + 20]);
    read(&env, &base, 3 * CHUNK_BYTES + 5, CHUNK - 5).unwrap();
    assert_eq!(guest(&fake, CHUNK - 5), content(4)[3 * CHUNK + 5..4 * CHUNK]);
}

#[test]
fn a_read_that_spans_several_segments_fills_each_from_its_own_bytes() {
    let (fake, env, base) = served(3);
    let segments =
        [Segment { address: TARGET, length: 100 }, Segment { address: TARGET + 4096, length: CHUNK }];
    let reading = base.clone();
    finished(&env, async move { reading.read(CHUNK_BYTES - 50, &segments).await.unwrap() });
    let all = content(3);
    assert_eq!(guest(&fake, 100), all[CHUNK - 50..CHUNK + 50]);
    let second = fake.guest.borrow()[usize::try_from(TARGET).unwrap() + 4096..][..CHUNK].to_vec();
    assert_eq!(second, all[CHUNK + 50..2 * CHUNK + 50]);
}

#[test]
fn neighbouring_missing_chunks_are_one_request_and_a_long_run_is_cut_at_the_request_limit() {
    let (fake, env, base) = served(40);
    read(&env, &base, 2 * CHUNK_BYTES, 5 * CHUNK).unwrap();
    assert_eq!(fake.request_log()[1], (2 * CHUNK_BYTES, 7 * CHUNK_BYTES - 1, CacheMode::Default));
    read(&env, &base, 10 * CHUNK_BYTES, 20 * CHUNK).unwrap();
    let log = fake.request_log();
    assert_eq!(log[2], (10 * CHUNK_BYTES, 26 * CHUNK_BYTES - 1, CacheMode::Default));
    assert_eq!(log[3], (26 * CHUNK_BYTES, 30 * CHUNK_BYTES - 1, CacheMode::Default));
    assert_eq!(guest(&fake, 20 * CHUNK), content(40)[10 * CHUNK..30 * CHUNK]);
}

#[test]
fn a_sequential_read_starts_read_ahead_that_serves_the_next_reads_and_grows_the_window() {
    let (fake, env, base) = served(40);
    read(&env, &base, CHUNK_BYTES, CHUNK).unwrap();
    let log = fake.request_log();
    assert_eq!(log[1], (CHUNK_BYTES, 2 * CHUNK_BYTES - 1, CacheMode::Default));
    assert_eq!(log[2], (2 * CHUNK_BYTES, 6 * CHUNK_BYTES - 1, CacheMode::Default));
    read(&env, &base, 2 * CHUNK_BYTES, 4 * CHUNK).unwrap();
    assert_eq!(fake.requests.borrow().len(), 3 + 1);
    assert_eq!(fake.request_log()[3], (6 * CHUNK_BYTES, 14 * CHUNK_BYTES - 1, CacheMode::Default));
    assert_eq!(guest(&fake, 4 * CHUNK), content(40)[2 * CHUNK..6 * CHUNK]);
}

#[test]
fn a_random_read_starts_no_read_ahead() {
    let (fake, env, base) = served(40);
    read(&env, &base, 20 * CHUNK_BYTES, CHUNK).unwrap();
    assert_eq!(fake.requests.borrow().len(), 2);
}

#[test]
fn a_chunk_already_being_fetched_is_waited_for_not_fetched_again() {
    let (fake, env, base) = served(40);
    fake.hold_stream.set(true);
    let (first, second) = (base.clone(), base.clone());
    let one =
        start(
            &env,
            async move { first.read(20 * CHUNK_BYTES, &[Segment { address: TARGET, length: 64 }]).await },
        );
    let two = start(&env, async move {
        second.read(20 * CHUNK_BYTES + 64, &[Segment { address: TARGET + 64, length: 64 }]).await
    });
    assert!(one.is_pending() && two.is_pending());
    assert_eq!(fake.requests.borrow().len(), 2);
    fake.advance_streams(CHUNK);
    env.executor.run();
    assert!(one.take().unwrap().is_ok() && two.take().unwrap().is_ok());
    assert_eq!(guest(&fake, 128), content(40)[20 * CHUNK..20 * CHUNK + 128]);
}

#[test]
fn a_read_is_released_as_soon_as_its_own_chunks_arrived_not_when_the_whole_run_did() {
    let (fake, env, base) = served(40);
    fake.hold_stream.set(true);
    let (long, short) = (base.clone(), base.clone());
    let all = start(&env, async move {
        long.read(20 * CHUNK_BYTES, &[Segment { address: TARGET, length: 2 * CHUNK }]).await
    });
    let first = start(&env, async move {
        short.read(20 * CHUNK_BYTES, &[Segment { address: TARGET + 4 * CHUNK_BYTES, length: 10 }]).await
    });
    fake.advance_streams(CHUNK);
    env.executor.run();
    assert!(!first.is_pending());
    assert!(all.is_pending());
    fake.advance_streams(CHUNK);
    env.executor.run();
    assert!(all.take().unwrap().is_ok());
}

#[test]
fn a_failed_demand_read_fails_and_the_next_read_asks_again() {
    let (fake, env, base) = served(40);
    fake.server.borrow_mut().fail_after = Some(1);
    assert_eq!(read(&env, &base, 20 * CHUNK_BYTES, 8).unwrap_err().to_string(), "Failed to fetch");
    fake.server.borrow_mut().fail_after = None;
    read(&env, &base, 20 * CHUNK_BYTES, 8).unwrap();
    assert_eq!(guest(&fake, 8), content(40)[20 * CHUNK..20 * CHUNK + 8]);
}

#[test]
fn a_failed_read_ahead_is_logged_and_the_chunks_are_fetched_when_asked_for() {
    let (fake, env, base) = served(40);
    fake.server.borrow_mut().fail_after = Some(2);
    read(&env, &base, CHUNK_BYTES, CHUNK).unwrap();
    assert!(fake.log_text().contains(&format!(
        "[host] {URL}: read-ahead {}-{} failed (Failed to fetch); reading lazily",
        2 * CHUNK_BYTES,
        6 * CHUNK_BYTES - 1
    )));
    fake.server.borrow_mut().fail_after = None;
    read(&env, &base, 3 * CHUNK_BYTES, 8).unwrap();
    assert_eq!(guest(&fake, 8), content(40)[3 * CHUNK..3 * CHUNK + 8]);
}

#[test]
fn a_body_that_ends_early_is_an_error_naming_the_range() {
    let (fake, env, base) = served(40);
    fake.server.borrow_mut().short_by = 10;
    let error = read(&env, &base, 20 * CHUNK_BYTES, 8).unwrap_err().to_string();
    assert_eq!(
        error,
        format!("{URL}: range {}-{}: short range read", 20 * CHUNK_BYTES, 21 * CHUNK_BYTES - 1)
    );
}

#[test]
fn a_connection_that_breaks_mid_body_keeps_the_chunks_that_arrived() {
    let (fake, env, base) = served(40);
    fake.server.borrow_mut().fail_body_after = Some(CHUNK + 5);
    fake.piece.set(CHUNK);
    let error = read(&env, &base, 20 * CHUNK_BYTES, 3 * CHUNK).unwrap_err().to_string();
    assert_eq!(error, "the connection was reset");
    fake.server.borrow_mut().fail_body_after = None;
    let requests = fake.requests.borrow().len();
    read(&env, &base, 20 * CHUNK_BYTES, 8).unwrap();
    assert_eq!(fake.requests.borrow().len(), requests);
    assert_eq!(guest(&fake, 8), content(40)[20 * CHUNK..20 * CHUNK + 8]);
}

#[test]
fn an_image_with_a_validator_is_fetched_from_the_cache_first_and_reloaded_once_when_it_changed() {
    let fake = Fake::new(GUEST_BYTES);
    fake.serve(content(40));
    fake.server.borrow_mut().etag = Some("\"a\"".to_owned());
    let env = fake.env();
    let base = finished(&env, {
        let env = env.clone();
        async move { open_base(&env, URL).await.unwrap() }
    });
    fake.reply_etags.borrow_mut().extend([Some("\"b\"".to_owned()), Some("\"a\"".to_owned())]);
    read(&env, &base, 20 * CHUNK_BYTES, 8).unwrap();
    let log = fake.request_log();
    assert_eq!((log[1].2, log[2].2), (CacheMode::ForceCache, CacheMode::Reload));
    assert_eq!(guest(&fake, 8), content(40)[20 * CHUNK..20 * CHUNK + 8]);
}

#[test]
fn an_image_that_changed_even_after_the_reload_is_refused_with_both_validators() {
    let fake = Fake::new(GUEST_BYTES);
    fake.serve(content(40));
    fake.server.borrow_mut().etag = Some("\"a\"".to_owned());
    let env = fake.env();
    let base = finished(&env, {
        let env = env.clone();
        async move { open_base(&env, URL).await.unwrap() }
    });
    fake.reply_etags.borrow_mut().extend([Some("\"b\"".to_owned()), Some("\"c\"".to_owned())]);
    let error = read(&env, &base, 20 * CHUNK_BYTES, 8).unwrap_err().to_string();
    let what = format!("range {}-{}", 20 * CHUNK_BYTES, 21 * CHUNK_BYTES - 1);
    let size = 40 * CHUNK_BYTES;
    assert_eq!(
        error,
        format!(
            "{URL}: {what}: the image changed since it was opened (size {size}, \"c\"; opened as {size}, \"a\")"
        )
    );
}

#[test]
fn an_image_whose_size_changed_is_refused_even_without_a_validator() {
    let (fake, env, base) = served(40);
    fake.serve(content(39));
    let error = read(&env, &base, 20 * CHUNK_BYTES, 8).unwrap_err().to_string();
    assert!(error.contains("the image changed since it was opened (size 10223616, no validator; opened as 10485760, no validator)"), "{error}");
}

#[test]
fn the_disk_view_of_an_image_is_whole_sectors_and_read_only() {
    let fake = Fake::new(GUEST_BYTES);
    let mut bytes = content(2);
    bytes.truncate(2 * CHUNK - 100);
    fake.serve(bytes);
    let env = fake.env();
    let disk = finished(&env, {
        let env = env.clone();
        async move { HttpDisk::new(open_base(&env, URL).await.unwrap()) }
    });
    assert_eq!(disk.size(), (2 * CHUNK_BYTES - 100) / 512 * 512);
}

#[test]
fn the_last_chunk_of_an_image_that_is_not_whole_chunks_is_read_to_its_end() {
    let fake = Fake::new(GUEST_BYTES);
    let mut bytes = content(3);
    bytes.truncate(2 * CHUNK + 1000);
    fake.serve(bytes.clone());
    let env = fake.env();
    let base = finished(&env, {
        let env = env.clone();
        async move { open_base(&env, URL).await.unwrap() }
    });
    read(&env, &base, 2 * CHUNK_BYTES, 1000).unwrap();
    assert_eq!(guest(&fake, 1000), bytes[2 * CHUNK..]);
}

#[test]
fn the_head_of_an_image_is_read_into_memory() {
    let (_, env, base) = served(3);
    let head = finished(&env, async move { base.read_head(3000).await.unwrap() });
    assert_eq!(head, content(3)[..3000]);
}
