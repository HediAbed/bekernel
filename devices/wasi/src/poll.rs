use std::rc::Rc;

use device_kit::Host;

use crate::descriptors::Descriptor;
use crate::errno::Errno;
use crate::error::WasiError;
use crate::memory::{index, le_u16, le_u32, le_u64, put, read_exact, zeroed};
use crate::platform::{Checked, Platform};
use crate::wasi::Wasi;

const SUBSCRIPTION_BYTES: usize = 48;
const SUBSCRIPTION_STRIDE: u64 = SUBSCRIPTION_BYTES as u64;
pub const MAX_SUBSCRIPTIONS: u32 = 4096;
const SUBSCRIPTION_TAG_OFFSET: usize = 8;
const SUBSCRIPTION_CLOCK_OFFSET: usize = 16;
const SUBSCRIPTION_DESCRIPTOR_OFFSET: usize = 16;
const SUBSCRIPTION_TIMEOUT_OFFSET: usize = 24;
const SUBSCRIPTION_FLAGS_OFFSET: usize = 40;
const ABSOLUTE_TIME: u16 = 1;

const EVENT_BYTES: usize = 32;
const EVENT_ERROR_OFFSET: usize = 8;
const EVENT_TYPE_OFFSET: usize = 10;
const EVENT_BYTES_READY_OFFSET: usize = 16;

const CLOCK_TAG: u8 = 0;
const READ_TAG: u8 = 1;
const WRITE_TAG: u8 = 2;

const NANOSECONDS_PER_MILLISECOND: f64 = 1_000_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Clock { clock: u32, deadline: i128 },
    Descriptor(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Subscription {
    userdata: u64,
    tag: u8,
    source: Source,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Event {
    userdata: u64,
    tag: u8,
    error: Errno,
    bytes_ready: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingPoll {
    subscriptions: Vec<Subscription>,
    events_at: u32,
    count_at: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollStart {
    Answered,
    Waiting,
}

impl Subscription {
    fn parse(host: &mut impl Platform, record: &[u8]) -> Result<Self, WasiError> {
        let tag = record[SUBSCRIPTION_TAG_OFFSET];
        let source = if tag == CLOCK_TAG {
            let clock = le_u32(record, SUBSCRIPTION_CLOCK_OFFSET);
            let timeout = i128::from(le_u64(record, SUBSCRIPTION_TIMEOUT_OFFSET));
            let absolute = le_u16(record, SUBSCRIPTION_FLAGS_OFFSET) & ABSOLUTE_TIME != 0;
            let origin = if absolute { 0 } else { i128::from(host.checked_clock_ns(clock)?) };
            Source::Clock { clock, deadline: origin + timeout }
        } else {
            Source::Descriptor(le_u32(record, SUBSCRIPTION_DESCRIPTOR_OFFSET))
        };
        Ok(Self { userdata: le_u64(record, 0), tag, source })
    }

    fn event(&self, error: Errno, bytes_ready: u64) -> Event {
        Event { userdata: self.userdata, tag: self.tag, error, bytes_ready }
    }

    fn readiness(&self, host: &mut impl Platform, wasi: &Wasi) -> Result<Option<Event>, WasiError> {
        match self.source {
            Source::Clock { clock, deadline } => {
                let now = i128::from(host.checked_clock_ns(clock)?);
                Ok((now >= deadline).then(|| self.event(Errno::Success, 0)))
            }
            Source::Descriptor(number) => self.descriptor_event(host, wasi.descriptor(number)),
        }
    }

    fn descriptor_event(
        &self,
        host: &mut impl Platform,
        descriptor: Option<Descriptor>,
    ) -> Result<Option<Event>, WasiError> {
        let ready = match descriptor {
            None | Some(Descriptor::Root) => Some((Errno::BadDescriptor, 0)),
            Some(found) if self.tag == READ_TAG => read_readiness(host, found)?,
            Some(found) => Some((write_error(self.tag, found), 0)),
        };
        Ok(ready.map(|(error, bytes_ready)| self.event(error, bytes_ready)))
    }
}

fn read_readiness(
    host: &mut impl Platform,
    descriptor: Descriptor,
) -> Result<Option<(Errno, u64)>, WasiError> {
    Ok(match descriptor {
        Descriptor::Stdin => {
            let queued = host.checked_stdin_queued()?;
            (queued != 0).then_some((Errno::Success, queued))
        }
        Descriptor::File(file) => Some((Errno::Success, file.remaining())),
        _ => Some((Errno::BadDescriptor, 0)),
    })
}

fn write_error(tag: u8, descriptor: Descriptor) -> Errno {
    if tag == WRITE_TAG && descriptor != Descriptor::Stdin { Errno::Success } else { Errno::BadDescriptor }
}

impl Event {
    fn encode(&self, record: &mut [u8]) {
        put(record, 0, &self.userdata.to_le_bytes());
        put(record, EVENT_ERROR_OFFSET, &(self.error as u16).to_le_bytes());
        record[EVENT_TYPE_OFFSET] = self.tag;
        put(record, EVENT_BYTES_READY_OFFSET, &self.bytes_ready.to_le_bytes());
    }
}

fn ready_events(
    host: &mut impl Platform,
    wasi: &Wasi,
    subscriptions: &[Subscription],
) -> Result<Vec<Event>, WasiError> {
    let mut events = Vec::new();
    for subscription in subscriptions {
        events.extend(subscription.readiness(host, wasi)?);
    }
    Ok(events)
}

#[allow(clippy::cast_precision_loss)]
fn milliseconds_until(now: u64, deadline: i128) -> f64 {
    (deadline - i128::from(now)) as f64 / NANOSECONDS_PER_MILLISECOND
}

fn parse_all(host: &mut impl Platform, bytes: &[u8], count: usize) -> Result<Vec<Subscription>, WasiError> {
    let mut subscriptions = Vec::new();
    subscriptions.try_reserve_exact(count).map_err(|_| WasiError::NoMemory)?;
    let (records, _) = bytes.as_chunks::<SUBSCRIPTION_BYTES>();
    for record in records {
        subscriptions.push(Subscription::parse(host, record)?);
    }
    Ok(subscriptions)
}

fn write_events(
    host: &mut impl Host,
    events_at: u32,
    count_at: u32,
    events: &[Event],
) -> Result<(), WasiError> {
    let mut bytes = zeroed(events.len().checked_mul(EVENT_BYTES).ok_or(WasiError::NoMemory)?)?;
    for (record, event) in bytes.as_chunks_mut::<EVENT_BYTES>().0.iter_mut().zip(events) {
        event.encode(record);
    }
    if !bytes.is_empty() {
        host.write_guest(u64::from(events_at), &bytes)?;
    }
    let count = u32::try_from(events.len()).unwrap_or(u32::MAX);
    Ok(host.write_guest(u64::from(count_at), &count.to_le_bytes())?)
}

impl Wasi {
    pub fn poll_begin<H: Platform>(
        &self,
        host: &mut H,
        subscriptions_at: u32,
        events_at: u32,
        count: u32,
        count_at: u32,
    ) -> Result<PollStart, WasiError> {
        if count == 0 || count > MAX_SUBSCRIPTIONS {
            return Err(WasiError::InvalidArgument);
        }
        let table_bytes = u64::from(count) * SUBSCRIPTION_STRIDE;
        let bytes = read_exact(host, u64::from(subscriptions_at), table_bytes)?;
        let subscriptions = parse_all(host, &bytes, index(count))?;
        let events = ready_events(host, self, &subscriptions)?;
        if events.is_empty() {
            *self.pending_poll.borrow_mut() =
                Some(Rc::new(PendingPoll { subscriptions, events_at, count_at }));
            return Ok(PollStart::Waiting);
        }
        write_events(host, events_at, count_at, &events)?;
        Ok(PollStart::Answered)
    }

    pub fn poll_complete<H: Platform>(&self, host: &mut H) -> Result<(), WasiError> {
        let pending = self.pending_poll.borrow_mut().take().ok_or(WasiError::InvalidArgument)?;
        let events = ready_events(host, self, &pending.subscriptions)?;
        write_events(host, pending.events_at, pending.count_at, &events)
    }

    pub fn poll_wait_ms<H: Platform>(&self, host: &mut H) -> Result<f64, WasiError> {
        let pending = self.pending_poll.borrow().clone();
        let mut wait = f64::INFINITY;
        for subscription in pending.iter().flat_map(|pending| pending.subscriptions.iter()) {
            if let Source::Clock { clock, deadline } = subscription.source {
                wait = wait.min(milliseconds_until(host.checked_clock_ns(clock)?, deadline));
            }
        }
        Ok(wait)
    }
}
