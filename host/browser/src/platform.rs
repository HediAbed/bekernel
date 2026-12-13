use std::cell::{Cell, RefCell};

use device_kit::guest_offset;
use host_core::{
    Body, ByteRange, CacheMode, Completion, FileError, FileErrorKind, Files, Guest, Handle, Reply, Runtime,
    Stream, Support, Transport, TransportError, oneshot,
};

use crate::abi;
use crate::abi::Bridge;
use crate::callback::Answer;
use crate::guest::{BrowserHost, GuestLink, Raise};
use crate::js::{Js, Value};
use crate::reactor::{self, Event, executor};

const NOT_FOUND: &str = "NotFoundError";
const IN_USE: &str = "NoModificationAllowedError";
const NO_CALLBACK: u32 = 0;

#[derive(Default)]
struct LogSink(Option<Answer>);

impl std::fmt::Debug for LogSink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("LogSink")
    }
}

#[derive(Debug, Default)]
pub struct BrowserPlatform {
    own: Cell<Handle>,
    guest: Cell<Handle>,
    guest_size: Cell<u64>,
    bridge: Cell<Option<Bridge>>,
    raise_irq: Cell<Option<fn(u32)>>,
    log_callback: RefCell<LogSink>,
}

fn file_error(error: Handle) -> FileError {
    let name = abi::error_name_of(error);
    let message = abi::error_message_of(error);
    let kind = match name.as_str() {
        NOT_FOUND => FileErrorKind::NotFound,
        IN_USE => FileErrorKind::InUse,
        _ => FileErrorKind::Other,
    };
    FileError { kind, name, message }
}

fn transport_error(error: Handle) -> TransportError {
    TransportError(abi::error_message_of(error))
}

async fn open_synchronous(directory: Handle, name: &str, create: bool) -> Result<Handle, FileError> {
    let (tag, file) = reactor::request(handle_or_error);
    abi::start_file(directory, name, create, tag);
    let file = file.await?;
    let (tag, synchronous) = reactor::request(handle_or_error);
    abi::start_sync(file, tag);
    let opened = synchronous.await;
    abi::release(file);
    opened
}

fn handle_or_error(event: Event) -> Result<Handle, FileError> {
    if event.failed { Err(file_error(event.value())) } else { Ok(event.keep()) }
}

fn outcome_of<T>(result: Result<T, Value>) -> Result<T, FileError> {
    result.map_err(|error| file_error(error.handle()))
}

impl BrowserPlatform {
    pub fn attach_own(&self, memory: Handle) {
        self.own.set(memory);
    }

    pub fn attach_guest(&self, memory: Handle) {
        self.guest.set(memory);
        self.guest_size.set(abi::length_of(memory));
        self.bridge.set(None);
    }

    pub fn attach_bridge(&self, bridge: Bridge) {
        self.bridge.set(Some(bridge));
    }

    pub fn attach_raise(&self, notify: fn(u32)) {
        self.raise_irq.set(Some(notify));
    }

    pub fn attach_log(&self, callback: Answer) {
        self.log_callback.borrow_mut().0 = Some(callback);
    }

    #[must_use]
    pub fn own(&self) -> Handle {
        self.own.get()
    }

    #[must_use]
    pub fn guest_size(&self) -> u64 {
        self.guest_size.get()
    }

    #[must_use]
    pub fn guest_memory(&self) -> Handle {
        self.guest.get()
    }

    #[must_use]
    pub fn host(&self, raise: Option<u32>) -> BrowserHost {
        self.linked_host(raise, None)
    }

    #[must_use]
    pub fn bridged_host(&self) -> BrowserHost {
        self.linked_host(None, self.bridge.get())
    }

    fn linked_host(&self, raise: Option<u32>, bridge: Option<Bridge>) -> BrowserHost {
        let raise = raise.zip(self.raise_irq.get()).map(|(line, notify)| Raise { notify, line });
        let link =
            GuestLink { own: self.own.get(), guest: self.guest.get(), size: self.guest_size.get(), bridge };
        BrowserHost::new(link, raise)
    }

    #[must_use]
    pub fn monotonic_ms(&self) -> u64 {
        host_core_milliseconds(abi::monotonic())
    }

    pub fn read_text(&self, source: Handle, length: usize) -> String {
        let mut bytes = vec![0; length];
        abi::copy_to_memory(self.own.get(), &mut bytes, source, 0);
        String::from_utf8_lossy(&bytes).into_owned()
    }

    pub fn read_bytes(&self, source: Handle, offset: usize, length: usize) -> Vec<u8> {
        let mut bytes = vec![0; length];
        abi::copy_to_memory(self.own.get(), &mut bytes, source, offset);
        bytes
    }

    fn handle_list(names: Handle) -> Vec<String> {
        (0..abi::name_count(names)).map(|index| abi::name_at(names, index)).collect()
    }
}

impl Guest for BrowserPlatform {
    fn size(&self) -> u64 {
        self.guest_size.get()
    }

    fn store(&self, address: u64, bytes: &[u8]) {
        if let Ok(start) = guest_offset(address, bytes.len(), self.size()) {
            abi::copy_from_memory(self.guest.get(), start, self.own.get(), bytes);
        }
    }

    fn load(&self, address: u64, target: &mut [u8]) {
        if let Ok(start) = guest_offset(address, target.len(), self.size()) {
            abi::copy_to_memory(self.own.get(), target, self.guest.get(), start);
        }
    }

    fn zero(&self, address: u64, length: usize) {
        if let Ok(start) = guest_offset(address, length, self.size()) {
            abi::zero_fill(self.guest.get(), start, length);
        }
    }
}

impl Runtime for BrowserPlatform {
    fn now_ms(&self) -> u64 {
        host_core_milliseconds(abi::now())
    }

    fn random(&self, target: &mut [u8]) {
        abi::fill_random(target);
    }

    fn sleep(&self, milliseconds: u64) -> Completion<()> {
        let (tag, completion) = reactor::request(|_| ());
        let _timer = abi::start_timer(crate::js::wide(milliseconds), tag, 0);
        completion
    }

    fn log(&self, message: &str) {
        let callback = self.log_callback.borrow().0.clone();
        match callback {
            Some(callback) => callback(NO_CALLBACK, message),
            None => abi::log_line(message),
        }
    }
}

fn host_core_milliseconds(now: f64) -> u64 {
    device_kit::number::exact_u64(now.floor()).unwrap_or_default()
}

impl Files for BrowserPlatform {
    fn support(&self) -> Support {
        if !abi::has_storage() {
            Support::NoStorage
        } else if !abi::is_secure() {
            Support::InsecureContext
        } else if !abi::in_dedicated_worker() {
            Support::NotDedicatedWorker
        } else {
            Support::Available
        }
    }

    fn root(&self) -> Completion<Result<Handle, FileError>> {
        let (tag, completion) = reactor::request(handle_or_error);
        abi::start_root(tag);
        completion
    }

    fn child(&self, directory: Handle, name: &str) -> Completion<Result<Handle, FileError>> {
        let (tag, completion) = reactor::request(handle_or_error);
        abi::start_child(directory, name, tag);
        completion
    }

    fn list(&self, directory: Handle) -> Completion<Result<Vec<String>, FileError>> {
        let (tag, completion) = reactor::request(|event| {
            let names = handle_or_error(event)?;
            let list = Self::handle_list(names);
            abi::release(names);
            Ok(list)
        });
        abi::start_names(directory, tag);
        completion
    }

    fn open(&self, directory: Handle, name: &str, create: bool) -> Completion<Result<Handle, FileError>> {
        let (sender, completion) = oneshot();
        let name = name.to_owned();
        executor().spawn(async move { sender.send(open_synchronous(directory, &name, create).await) });
        completion
    }

    fn remove(&self, directory: Handle, name: &str) -> Completion<Result<(), FileError>> {
        let (tag, completion) = reactor::request(|event| handle_or_error(event).map(|_| ()));
        abi::start_remove(directory, name, tag);
        completion
    }

    fn read(&self, file: Handle, at: u64, target: &mut [u8]) -> Result<usize, FileError> {
        let offset = target.as_ptr().addr();
        outcome_of(abi::file_read(file, self.own.get(), offset, target.len(), at))
    }

    fn write(&self, file: Handle, at: u64, bytes: &[u8]) -> Result<usize, FileError> {
        outcome_of(abi::file_write(file, self.own.get(), bytes.as_ptr().addr(), bytes.len(), at))
    }

    fn read_guest(&self, file: Handle, at: u64, address: u64, length: usize) -> Result<usize, FileError> {
        let start = usize::try_from(address).unwrap_or(usize::MAX);
        outcome_of(abi::file_read(file, self.guest.get(), start, length, at))
    }

    fn write_guest(&self, file: Handle, at: u64, address: u64, length: usize) -> Result<usize, FileError> {
        let start = usize::try_from(address).unwrap_or(usize::MAX);
        outcome_of(abi::file_write(file, self.guest.get(), start, length, at))
    }

    fn length(&self, file: Handle) -> Result<u64, FileError> {
        outcome_of(abi::file_size(file))
    }

    fn flush(&self, file: Handle) -> Result<(), FileError> {
        outcome_of(abi::file_flush(file))
    }

    fn close(&self, file: Handle) -> Result<(), FileError> {
        let outcome = outcome_of(abi::file_close(file));
        abi::release(file);
        outcome
    }
}

impl Transport for BrowserPlatform {
    fn fetch(
        &self,
        url: &str,
        range: ByteRange,
        cache: CacheMode,
    ) -> Completion<Result<Reply, TransportError>> {
        let (tag, completion) = reactor::request(|event| {
            if event.failed {
                return Err(transport_error(event.value()));
            }
            let status = u16::try_from(abi::response_status(event.value())).unwrap_or(u16::MAX);
            Ok(Reply { status, response: event.keep() })
        });
        let header = format!("bytes={}-{}", range.start, range.last);
        abi::start_fetch(url, &header, cache_text(cache), tag);
        completion
    }

    fn header(&self, response: Handle, name: &str) -> Option<String> {
        abi::header_of(response, name)
    }

    fn stream(
        &self,
        response: Handle,
        buffer: Handle,
        _capacity: usize,
    ) -> Stream<Result<Body, TransportError>> {
        crate::body::stream(response, buffer)
    }

    fn cancel(&self, response: Handle) {
        abi::cancel_body(response);
    }

    fn allocate(&self, length: usize) -> Handle {
        abi::new_buffer(length)
    }

    fn release(&self, handle: Handle) {
        abi::release(handle);
    }

    fn copy_to_guest(&self, source: Handle, offset: usize, address: u64, length: usize) {
        if let Ok(start) = guest_offset(address, length, self.size()) {
            abi::copy_between(self.guest.get(), start, source, offset, length);
        }
    }

    fn copy_to_memory(&self, source: Handle, offset: usize, target: &mut [u8]) {
        abi::copy_to_memory(self.own.get(), target, source, offset);
    }
}

fn cache_text(cache: CacheMode) -> &'static str {
    match cache {
        CacheMode::Default => "default",
        CacheMode::ForceCache => "force-cache",
        CacheMode::Reload => "reload",
    }
}
