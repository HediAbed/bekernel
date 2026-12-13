use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::ranges::{finished_chunks, total_of};
use super::{
    CHUNK_BYTES, Cache, Chunk, HttpBase, HttpError, Inner, MAX_REQUEST_BYTES, READ_AHEAD_BYTES,
    validator_text,
};
use crate::handle::Handle;
use crate::platform::{ByteRange, CacheMode, Env, Reply, TransportError};
use crate::task::Notify;

const PARTIAL_CONTENT: u16 = 206;
const FIRST_SUCCESS: u16 = 200;
const LAST_SUCCESS: u16 = 299;
const CONTENT_RANGE: &str = "content-range";
const ETAG: &str = "etag";
const LAST_MODIFIED: &str = "last-modified";
const UNKNOWN_TOTAL: i64 = -1;

#[derive(Debug)]
pub(super) struct Run {
    pub first: u64,
    pub end: u64,
    pub ahead: bool,
    pub notifies: Vec<Notify<Result<(), HttpError>>>,
    pub settled: Cell<usize>,
}

impl Run {
    pub fn what(&self, base: &Inner) -> String {
        let (start, stop) = base.span(self.first, self.end);
        format!("{} {}-{}", if self.ahead { "read-ahead" } else { "range" }, start, stop - 1)
    }
}

impl Inner {
    pub fn span(&self, first: u64, end: u64) -> (u64, u64) {
        (first * CHUNK_BYTES, self.size.min(end * CHUNK_BYTES))
    }

    fn validator_of(&self, response: Handle) -> String {
        let transport = &self.env.transport;
        transport
            .header(response, ETAG)
            .or_else(|| transport.header(response, LAST_MODIFIED))
            .unwrap_or_default()
    }

    fn discard(&self, reply: Reply) {
        self.env.transport.cancel(reply.response);
        self.env.transport.release(reply.response);
    }

    fn accept(&self, reply: Reply, what: &str) -> Result<(), HttpError> {
        if reply.status != PARTIAL_CONTENT {
            return Err(HttpError::RangeStatus {
                url: self.url.clone(),
                what: what.to_owned(),
                status: reply.status,
            });
        }
        let total = self
            .env
            .transport
            .header(reply.response, CONTENT_RANGE)
            .and_then(|text| total_of(&text))
            .map_or(UNKNOWN_TOTAL, |total| i64::try_from(total).unwrap_or(i64::MAX));
        let found = self.validator_of(reply.response);
        let changed = !self.validator.is_empty() && !found.is_empty() && found != self.validator;
        if i64::try_from(self.size).is_ok_and(|size| size == total) && !changed {
            return Ok(());
        }
        Err(HttpError::Changed {
            url: self.url.clone(),
            what: what.to_owned(),
            total,
            found: validator_text(&found).to_owned(),
            opened_size: self.size,
            opened: validator_text(&self.validator).to_owned(),
        })
    }

    async fn fetch(&self, range: ByteRange, cache: CacheMode) -> Result<Reply, HttpError> {
        Ok(self.env.transport.fetch(&self.url, range, cache).await?)
    }

    async fn checked(&self, range: ByteRange, cache: CacheMode, what: &str) -> Result<Reply, HttpError> {
        let reply = self.fetch(range, cache).await?;
        match self.accept(reply, what) {
            Ok(()) => Ok(reply),
            Err(error) => {
                self.discard(reply);
                Err(error)
            }
        }
    }

    async fn get(&self, range: ByteRange, what: &str) -> Result<Reply, HttpError> {
        if self.validator.is_empty() {
            return self.checked(range, CacheMode::Default, what).await;
        }
        let cached = self.fetch(range, CacheMode::ForceCache).await?;
        if self.accept(cached, what).is_ok() {
            return Ok(cached);
        }
        self.discard(cached);
        self.checked(range, CacheMode::Reload, what).await
    }

    pub(super) async fn run(&self, run: &Run) {
        let what = run.what(self);
        if let Err(error) = self.store_run(run, &what).await {
            self.fail_run(run, &what, &error);
        }
    }

    fn fail_run(&self, run: &Run, what: &str, error: &HttpError) {
        for index in run.settled.get()..run.notifies.len() {
            self.cache.borrow_mut().pending.remove(&(run.first + index as u64));
            run.notifies[index].settle(if run.ahead { Ok(()) } else { Err(error.clone()) });
        }
        run.settled.set(run.notifies.len());
        if run.ahead {
            self.env.runtime.log(&format!("[host] {}: {what} failed ({error}); reading lazily", self.url));
        }
    }

    async fn store_run(&self, run: &Run, what: &str) -> Result<(), HttpError> {
        let (start, stop) = self.span(run.first, run.end);
        let total = usize::try_from(stop - start).unwrap_or(usize::MAX);
        let reply = self.get(ByteRange { start, last: stop - 1 }, what).await?;
        let buffer = self.env.transport.allocate(total);
        let outcome = self.receive(run, what, reply.response, buffer, total).await;
        self.env.transport.release(reply.response);
        outcome
    }

    async fn receive(
        &self,
        run: &Run,
        what: &str,
        response: Handle,
        buffer: Handle,
        total: usize,
    ) -> Result<(), HttpError> {
        let stream = self.env.transport.stream(response, buffer, total);
        let chunk = usize::try_from(CHUNK_BYTES).unwrap_or(usize::MAX);
        loop {
            let body = stream.next().await?;
            for index in run.settled.get()..finished_chunks(body.received, total, chunk) {
                self.store_chunk(run, index, buffer);
            }
            if body.finished {
                return if body.received == total {
                    Ok(())
                } else {
                    Err(HttpError::ShortRead { url: self.url.clone(), what: what.to_owned() })
                };
            }
        }
    }

    fn store_chunk(&self, run: &Run, index: usize, buffer: Handle) {
        let chunk = run.first + index as u64;
        let offset = index * usize::try_from(CHUNK_BYTES).unwrap_or(usize::MAX);
        {
            let mut cache = self.cache.borrow_mut();
            cache.chunks.insert(chunk, Chunk { buffer, offset });
            cache.pending.remove(&chunk);
        }
        run.notifies[index].settle(Ok(()));
        run.settled.set(index + 1);
    }
}

async fn read_body(
    env: &Env,
    response: Handle,
    buffer: Handle,
    capacity: usize,
) -> Result<usize, TransportError> {
    let stream = env.transport.stream(response, buffer, capacity);
    loop {
        let body = stream.next().await?;
        if body.finished {
            return Ok(body.received);
        }
    }
}

pub async fn open_base(env: &Env, url: &str) -> Result<HttpBase, HttpError> {
    let range = ByteRange { start: 0, last: CHUNK_BYTES - 1 };
    let first = env.transport.fetch(url, range, CacheMode::ForceCache).await?;
    let outcome = open_from(env, url, &first).await;
    env.transport.release(first.response);
    outcome
}

async fn open_from(env: &Env, url: &str, first: &Reply) -> Result<HttpBase, HttpError> {
    if !(FIRST_SUCCESS..=LAST_SUCCESS).contains(&first.status) {
        return Err(HttpError::Status { url: url.to_owned(), status: first.status });
    }
    let total = env.transport.header(first.response, CONTENT_RANGE).and_then(|text| total_of(&text));
    let Some(size) = total.filter(|_| first.status == PARTIAL_CONTENT) else {
        env.transport.cancel(first.response);
        return Err(HttpError::NoRangeSupport { url: url.to_owned() });
    };
    let capacity = usize::try_from(CHUNK_BYTES).unwrap_or(usize::MAX);
    let buffer = env.transport.allocate(capacity);
    let received = read_body(env, first.response, buffer, capacity).await?;
    let validator = env
        .transport
        .header(first.response, ETAG)
        .or_else(|| env.transport.header(first.response, LAST_MODIFIED))
        .unwrap_or_default();
    let mut cache = Cache::default();
    if received as u64 == CHUNK_BYTES.min(size) {
        cache.chunks.insert(0, Chunk { buffer, offset: 0 });
    }
    Ok(HttpBase(Rc::new(Inner {
        env: env.clone(),
        url: url.to_owned(),
        size,
        validator,
        max_chunks: (MAX_REQUEST_BYTES / CHUNK_BYTES).max(1),
        ahead_max: (READ_AHEAD_BYTES / CHUNK_BYTES).max(1),
        cache: RefCell::new(cache),
    })))
}
