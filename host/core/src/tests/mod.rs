use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use crate::handle::Handle;
use crate::platform::{
    Body, ByteRange, CacheMode, Env, FileError, FileErrorKind, Files, Guest, Reply, Runtime, Support,
    Transport, TransportError,
};
use crate::task::{Completion, Executor, Feed, Sender, Stream, oneshot, ready, stream};

pub const ROOT: Handle = Handle::new(1);
pub const DIRECTORY: Handle = Handle::new(2);
const FIRST_FILE: u32 = 100;
const FIRST_BUFFER: u32 = 10_000;
const FIRST_RESPONSE: u32 = 20_000;

pub struct Response {
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

pub struct Server {
    pub content: Vec<u8>,
    pub etag: Option<String>,
    pub ranges: bool,
    pub fail_after: Option<usize>,
    pub fail_body_after: Option<usize>,
    pub short_by: usize,
}

type Task = Box<dyn FnOnce()>;

struct Held {
    feed: Feed<Result<Body, TransportError>>,
    received: usize,
    length: usize,
    fail_at: Option<usize>,
    done: bool,
}

pub struct Fake {
    pub guest: RefCell<Vec<u8>>,
    pub logs: RefCell<Vec<String>>,
    pub clock: Cell<u64>,
    sleepers: RefCell<Vec<(u64, Sender<()>)>>,
    pub support: Cell<Support>,
    pub files: RefCell<BTreeMap<String, Vec<u8>>>,
    opened: RefCell<HashMap<u32, String>>,
    next_file: Cell<u32>,
    pub hold: Cell<bool>,
    held: RefCell<Vec<Task>>,
    pub busy: RefCell<HashSet<String>>,
    pub fail_writes: Cell<bool>,
    pub short_writes: Cell<bool>,
    pub fail_root: Cell<bool>,
    pub opens: Cell<u32>,
    pub closes: RefCell<Vec<String>>,
    pub flushes: RefCell<Vec<String>>,
    pub removals: RefCell<Vec<String>>,
    pub server: RefCell<Server>,
    pub requests: RefCell<Vec<(ByteRange, CacheMode)>>,
    pub hold_stream: Cell<bool>,
    streams: RefCell<Vec<Held>>,
    buffers: RefCell<HashMap<u32, Vec<u8>>>,
    responses: RefCell<HashMap<u32, Response>>,
    next_buffer: Cell<u32>,
    next_response: Cell<u32>,
    pub piece: Cell<usize>,
    pub reply_etags: RefCell<Vec<Option<String>>>,
}

impl Fake {
    pub fn new(guest_bytes: usize) -> Rc<Self> {
        Rc::new(Self {
            guest: RefCell::new(vec![0; guest_bytes]),
            logs: RefCell::default(),
            clock: Cell::new(0),
            sleepers: RefCell::default(),
            support: Cell::new(Support::Available),
            files: RefCell::default(),
            opened: RefCell::default(),
            next_file: Cell::new(FIRST_FILE),
            hold: Cell::new(false),
            held: RefCell::default(),
            busy: RefCell::default(),
            fail_writes: Cell::new(false),
            short_writes: Cell::new(false),
            fail_root: Cell::new(false),
            opens: Cell::new(0),
            closes: RefCell::default(),
            flushes: RefCell::default(),
            removals: RefCell::default(),
            server: RefCell::new(Server {
                content: Vec::new(),
                etag: None,
                ranges: true,
                fail_after: None,
                fail_body_after: None,
                short_by: 0,
            }),
            requests: RefCell::default(),
            hold_stream: Cell::new(false),
            streams: RefCell::default(),
            buffers: RefCell::default(),
            responses: RefCell::default(),
            next_buffer: Cell::new(FIRST_BUFFER),
            next_response: Cell::new(FIRST_RESPONSE),
            piece: Cell::new(usize::MAX),
            reply_etags: RefCell::default(),
        })
    }

    pub fn env(self: &Rc<Self>) -> Env {
        Env::new(self, Executor::default())
    }

    pub fn log_text(&self) -> String {
        self.logs.borrow().join("\n")
    }

    pub fn release_held(&self) {
        let tasks = std::mem::take(&mut *self.held.borrow_mut());
        for task in tasks {
            task();
        }
    }

    pub fn advance(&self, milliseconds: u64) {
        self.clock.set(self.clock.get() + milliseconds);
        let now = self.clock.get();
        let due: Vec<_> = {
            let mut sleepers = self.sleepers.borrow_mut();
            let (due, later): (Vec<_>, Vec<_>) = sleepers.drain(..).partition(|(wake, _)| *wake <= now);
            *sleepers = later;
            due
        };
        for (_, sender) in due {
            sender.send(());
        }
    }

    fn defer<T: 'static>(&self, value: T) -> Completion<T> {
        if !self.hold.get() {
            return ready(value);
        }
        let (sender, completion) = oneshot();
        self.held.borrow_mut().push(Box::new(move || sender.send(value)));
        completion
    }

    fn error(kind: FileErrorKind, name: &str, message: &str) -> FileError {
        FileError { kind, name: name.to_owned(), message: message.to_owned() }
    }

    fn name_of(&self, file: Handle) -> String {
        self.opened.borrow().get(&file.raw()).cloned().unwrap_or_default()
    }

    pub fn put_file(&self, name: &str, bytes: Vec<u8>) {
        self.files.borrow_mut().insert(name.to_owned(), bytes);
    }

    pub fn file(&self, name: &str) -> Option<Vec<u8>> {
        self.files.borrow().get(name).cloned()
    }

    pub fn open_count(&self) -> usize {
        self.opened.borrow().len()
    }

    pub fn serve(&self, content: Vec<u8>) {
        self.server.borrow_mut().content = content;
    }

    pub fn request_log(&self) -> Vec<(u64, u64, CacheMode)> {
        self.requests.borrow().iter().map(|(range, cache)| (range.start, range.last, *cache)).collect()
    }
}

impl Guest for Fake {
    fn size(&self) -> u64 {
        self.guest.borrow().len() as u64
    }

    fn store(&self, address: u64, bytes: &[u8]) {
        let at = usize::try_from(address).unwrap();
        self.guest.borrow_mut()[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn load(&self, address: u64, target: &mut [u8]) {
        let at = usize::try_from(address).unwrap();
        target.copy_from_slice(&self.guest.borrow()[at..at + target.len()]);
    }

    fn zero(&self, address: u64, length: usize) {
        let at = usize::try_from(address).unwrap();
        self.guest.borrow_mut()[at..at + length].fill(0);
    }
}

impl Runtime for Fake {
    fn now_ms(&self) -> u64 {
        self.clock.get()
    }

    fn random(&self, target: &mut [u8]) {
        for (index, byte) in target.iter_mut().enumerate() {
            *byte = u8::try_from(index * 17 % 251).unwrap();
        }
    }

    fn sleep(&self, milliseconds: u64) -> Completion<()> {
        let (sender, completion) = oneshot();
        self.sleepers.borrow_mut().push((self.clock.get() + milliseconds, sender));
        completion
    }

    fn log(&self, message: &str) {
        self.logs.borrow_mut().push(message.to_owned());
    }
}

impl Files for Fake {
    fn support(&self) -> Support {
        self.support.get()
    }

    fn root(&self) -> Completion<Result<Handle, FileError>> {
        if self.fail_root.get() {
            return self.defer(Err(Self::error(FileErrorKind::Other, "SecurityError", "storage is blocked")));
        }
        self.defer(Ok(ROOT))
    }

    fn child(&self, _directory: Handle, _name: &str) -> Completion<Result<Handle, FileError>> {
        self.defer(Ok(DIRECTORY))
    }

    fn list(&self, _directory: Handle) -> Completion<Result<Vec<String>, FileError>> {
        self.defer(Ok(self.files.borrow().keys().cloned().collect()))
    }

    fn open(&self, _directory: Handle, name: &str, create: bool) -> Completion<Result<Handle, FileError>> {
        self.opens.set(self.opens.get() + 1);
        let held_open = self.opened.borrow().values().any(|open| open == name);
        let outcome = if held_open || self.busy.borrow().contains(name) {
            Err(Self::error(FileErrorKind::InUse, "NoModificationAllowedError", "the file is open elsewhere"))
        } else if !create && !self.files.borrow().contains_key(name) {
            Err(Self::error(FileErrorKind::NotFound, "NotFoundError", "no such file"))
        } else {
            self.files.borrow_mut().entry(name.to_owned()).or_default();
            let handle = self.next_file.get();
            self.next_file.set(handle + 1);
            self.opened.borrow_mut().insert(handle, name.to_owned());
            Ok(Handle::new(handle))
        };
        self.defer(outcome)
    }

    fn remove(&self, _directory: Handle, name: &str) -> Completion<Result<(), FileError>> {
        self.removals.borrow_mut().push(name.to_owned());
        self.files.borrow_mut().remove(name);
        self.defer(Ok(()))
    }

    fn read(&self, file: Handle, at: u64, target: &mut [u8]) -> Result<usize, FileError> {
        let files = self.files.borrow();
        let bytes = &files[&self.name_of(file)];
        let start = usize::try_from(at).unwrap().min(bytes.len());
        let count = target.len().min(bytes.len() - start);
        target[..count].copy_from_slice(&bytes[start..start + count]);
        Ok(count)
    }

    fn write(&self, file: Handle, at: u64, bytes: &[u8]) -> Result<usize, FileError> {
        if self.fail_writes.get() {
            return Err(Self::error(FileErrorKind::Other, "QuotaExceededError", "the disk is full"));
        }
        let name = self.name_of(file);
        let mut files = self.files.borrow_mut();
        let stored = files.get_mut(&name).unwrap();
        let start = usize::try_from(at).unwrap();
        if stored.len() < start + bytes.len() {
            stored.resize(start + bytes.len(), 0);
        }
        stored[start..start + bytes.len()].copy_from_slice(bytes);
        Ok(if self.short_writes.get() { bytes.len() - 1 } else { bytes.len() })
    }

    fn read_guest(&self, file: Handle, at: u64, address: u64, length: usize) -> Result<usize, FileError> {
        let mut scratch = vec![0; length];
        let count = Files::read(self, file, at, &mut scratch)?;
        self.store(address, &scratch[..count]);
        Ok(count)
    }

    fn write_guest(&self, file: Handle, at: u64, address: u64, length: usize) -> Result<usize, FileError> {
        let mut scratch = vec![0; length];
        self.load(address, &mut scratch);
        Files::write(self, file, at, &scratch)
    }

    fn length(&self, file: Handle) -> Result<u64, FileError> {
        Ok(self.files.borrow()[&self.name_of(file)].len() as u64)
    }

    fn flush(&self, file: Handle) -> Result<(), FileError> {
        self.flushes.borrow_mut().push(self.name_of(file));
        Ok(())
    }

    fn close(&self, file: Handle) -> Result<(), FileError> {
        let name = self.opened.borrow_mut().remove(&file.raw()).unwrap_or_default();
        self.closes.borrow_mut().push(name);
        Ok(())
    }
}

impl Transport for Fake {
    fn fetch(
        &self,
        _url: &str,
        range: ByteRange,
        cache: CacheMode,
    ) -> Completion<Result<Reply, TransportError>> {
        self.requests.borrow_mut().push((range, cache));
        let server = self.server.borrow();
        if server.fail_after.is_some_and(|limit| self.requests.borrow().len() > limit) {
            return self.defer(Err(TransportError("Failed to fetch".to_owned())));
        }
        let total = server.content.len();
        let last = usize::try_from(range.last).unwrap().min(total.saturating_sub(1));
        let start = usize::try_from(range.start).unwrap();
        let mut headers = HashMap::new();
        let etag = {
            let mut replies = self.reply_etags.borrow_mut();
            if replies.is_empty() { server.etag.clone() } else { replies.remove(0) }
        };
        if let Some(etag) = etag {
            headers.insert("etag".to_owned(), etag);
        }
        let (status, body) = if server.ranges {
            headers.insert("content-range".to_owned(), format!("bytes {start}-{last}/{total}"));
            (206, server.content[start..=last].to_vec())
        } else {
            (200, server.content.clone())
        };
        let id = self.next_response.get();
        self.next_response.set(id + 1);
        self.responses.borrow_mut().insert(id, Response { headers, body });
        self.defer(Ok(Reply { status, response: Handle::new(id) }))
    }

    fn header(&self, response: Handle, name: &str) -> Option<String> {
        self.responses.borrow().get(&response.raw())?.headers.get(name).cloned()
    }

    fn stream(
        &self,
        response: Handle,
        buffer: Handle,
        capacity: usize,
    ) -> Stream<Result<Body, TransportError>> {
        let (feed, items) = stream();
        let (body, fail_at, short) = {
            let responses = self.responses.borrow();
            let server = self.server.borrow();
            (responses[&response.raw()].body.clone(), server.fail_body_after, server.short_by)
        };
        let length = body.len().saturating_sub(short);
        assert!(length <= capacity || fail_at.is_some(), "the body is longer than the buffer");
        let mut buffers = self.buffers.borrow_mut();
        buffers.get_mut(&buffer.raw()).unwrap()[..length.min(capacity)]
            .copy_from_slice(&body[..length.min(capacity)]);
        drop(buffers);
        if self.hold_stream.get() {
            self.streams.borrow_mut().push(Held { feed, received: 0, length, fail_at, done: false });
        } else {
            Self::push_all(&feed, length, fail_at, self.piece.get());
        }
        items
    }

    fn cancel(&self, _response: Handle) {}

    fn allocate(&self, length: usize) -> Handle {
        let id = self.next_buffer.get();
        self.next_buffer.set(id + 1);
        self.buffers.borrow_mut().insert(id, vec![0; length]);
        Handle::new(id)
    }

    fn release(&self, handle: Handle) {
        self.responses.borrow_mut().remove(&handle.raw());
    }

    fn copy_to_guest(&self, source: Handle, offset: usize, address: u64, length: usize) {
        let buffers = self.buffers.borrow();
        self.store(address, &buffers[&source.raw()][offset..offset + length]);
    }

    fn copy_to_memory(&self, source: Handle, offset: usize, target: &mut [u8]) {
        let buffers = self.buffers.borrow();
        target.copy_from_slice(&buffers[&source.raw()][offset..offset + target.len()]);
    }
}

impl Fake {
    fn push_all(
        feed: &Feed<Result<Body, TransportError>>,
        length: usize,
        fail_at: Option<usize>,
        piece: usize,
    ) {
        let mut received = 0;
        while received < length {
            let next = (received + piece).min(length);
            if fail_at.is_some_and(|limit| next > limit) {
                feed.push(Err(TransportError("the connection was reset".to_owned())));
                return;
            }
            received = next;
            feed.push(Ok(Body { received, finished: false }));
        }
        feed.push(Ok(Body { received: length, finished: true }));
    }

    pub fn advance_streams(&self, bytes: usize) {
        for held in self.streams.borrow_mut().iter_mut().filter(|held| !held.done) {
            let next = (held.received + bytes).min(held.length);
            if held.fail_at.is_some_and(|limit| next > limit) {
                held.feed.push(Err(TransportError("the connection was reset".to_owned())));
                held.done = true;
                continue;
            }
            held.received = next;
            held.done = next >= held.length;
            held.feed.push(Ok(Body { received: next, finished: held.done }));
        }
    }
}

pub struct Outcome<T>(Rc<RefCell<Option<T>>>);

impl<T> Outcome<T> {
    pub fn take(&self) -> Option<T> {
        self.0.borrow_mut().take()
    }

    pub fn is_pending(&self) -> bool {
        self.0.borrow().is_none()
    }
}

pub fn start<T: 'static>(env: &Env, future: impl std::future::Future<Output = T> + 'static) -> Outcome<T> {
    let cell = Rc::new(RefCell::new(None));
    let target = Rc::clone(&cell);
    env.executor.spawn(async move {
        let value = future.await;
        *target.borrow_mut() = Some(value);
    });
    env.executor.run();
    Outcome(cell)
}

pub fn finished<T: 'static>(env: &Env, future: impl std::future::Future<Output = T> + 'static) -> T {
    start(env, future).take().expect("the work did not finish without waiting")
}
