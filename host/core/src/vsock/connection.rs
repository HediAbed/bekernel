use std::collections::VecDeque;

use super::peer::{Chunk, ConnectionKey, Peer, VsockError};
use super::wire::{
    HOST_CID, Header, OP_CREDIT_REQUEST, OP_CREDIT_UPDATE, OP_REQUEST, OP_RESPONSE, OP_RST, OP_RW,
    OP_SHUTDOWN, SHUTDOWN_RECEIVE, SHUTDOWN_SEND, TYPE_STREAM,
};

pub const BUFFER_BYTES: u32 = 256 * 1024;
const CREDIT_UPDATE_DIVISOR: u32 = 2;
const CLOSE_TIMEOUT_MS: u64 = 8000;
const CREDIT_RETRY_MS: u64 = 500;
const SHUTDOWN_BOTH: u32 = SHUTDOWN_RECEIVE | SHUTDOWN_SEND;

#[derive(Debug, Clone, Copy)]
pub struct Link {
    pub guest_cid: u64,
    pub max_payload: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    Keep,
    End { reset: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Connecting,
    Established,
    Closing,
}

pub type Outbox = Vec<Vec<u8>>;

#[derive(Debug)]
pub struct Connection<P> {
    key: ConnectionKey,
    state: State,
    since: u64,
    peer: P,
    awaiting_answer: bool,
    connect_timeout_ms: u64,
    pending: VecDeque<Vec<u8>>,
    sent: u32,
    peer_allocation: u32,
    peer_forwarded: u32,
    received: u32,
    forwarded: u32,
    announced: u32,
    shut_sent: u32,
    peer_shut: u32,
    close_wanted: bool,
    credit_asked: Option<u64>,
}

impl<P: Peer> Connection<P> {
    #[must_use]
    pub fn outgoing(key: ConnectionKey, peer: P, connect_timeout_ms: u64, now: u64) -> Self {
        Self::new(key, State::Connecting, peer, true, connect_timeout_ms, now)
    }

    #[must_use]
    pub fn accepted(key: ConnectionKey, peer: P, now: u64) -> Self {
        Self::new(key, State::Established, peer, false, 0, now)
    }

    fn new(
        key: ConnectionKey,
        state: State,
        peer: P,
        awaiting_answer: bool,
        connect_timeout_ms: u64,
        now: u64,
    ) -> Self {
        Self {
            key,
            state,
            since: now,
            peer,
            awaiting_answer,
            connect_timeout_ms,
            pending: VecDeque::new(),
            sent: 0,
            peer_allocation: 0,
            peer_forwarded: 0,
            received: 0,
            forwarded: 0,
            announced: 0,
            shut_sent: 0,
            peer_shut: 0,
            close_wanted: false,
            credit_asked: None,
        }
    }

    pub fn packet(&mut self, link: &Link, out: &mut Outbox, op: u16, flags: u32, payload: &[u8]) {
        self.announced = self.forwarded;
        let header = Header {
            src_cid: HOST_CID,
            dst_cid: link.guest_cid,
            src_port: self.key.local_port,
            dst_port: self.key.remote_port,
            length: 0,
            kind: TYPE_STREAM,
            op,
            flags,
            buf_alloc: BUFFER_BYTES,
            fwd_cnt: self.forwarded,
        };
        out.push(header.encode(payload));
    }

    pub fn request(&mut self, link: &Link, out: &mut Outbox) {
        self.packet(link, out, OP_REQUEST, 0, &[]);
    }

    pub fn accept_request(&mut self, link: &Link, out: &mut Outbox, header: &Header) {
        self.peer_allocation = header.buf_alloc;
        self.peer_forwarded = header.fwd_cnt;
        self.packet(link, out, OP_RESPONSE, 0, &[]);
    }

    fn credit(&self) -> i64 {
        i64::from(self.peer_allocation) - i64::from(self.sent.wrapping_sub(self.peer_forwarded))
    }

    pub fn queue_write(&mut self, link: &Link, out: &mut Outbox, bytes: Vec<u8>, now: u64) {
        if self.state != State::Established || self.close_wanted || self.shut_sent & SHUTDOWN_SEND != 0 {
            return;
        }
        if !bytes.is_empty() {
            self.pending.push_back(bytes);
        }
        self.flush(link, out, now);
    }

    pub fn close(&mut self, link: &Link, out: &mut Outbox, now: u64) -> Fate {
        if self.state == State::Connecting {
            self.packet(link, out, OP_RST, 0, &[]);
            return Fate::End { reset: true };
        }
        self.close_wanted = true;
        self.flush(link, out, now);
        Fate::Keep
    }

    fn shutdown(&mut self, link: &Link, out: &mut Outbox, flags: u32, now: u64) {
        let added = flags & !self.shut_sent;
        if added == 0 {
            return;
        }
        self.shut_sent |= added;
        self.packet(link, out, OP_SHUTDOWN, self.shut_sent, &[]);
        if self.shut_sent == SHUTDOWN_BOTH && self.state == State::Established {
            self.state = State::Closing;
            self.since = now;
        }
    }

    fn ask_for_credit(&mut self, link: &Link, out: &mut Outbox, now: u64) {
        if self.credit_asked.is_some() {
            return;
        }
        self.credit_asked = Some(now);
        self.packet(link, out, OP_CREDIT_REQUEST, 0, &[]);
    }

    pub fn flush(&mut self, link: &Link, out: &mut Outbox, now: u64) {
        if self.state == State::Connecting {
            return;
        }
        while !self.pending.is_empty() {
            let credit = self.credit();
            if credit <= 0 {
                self.ask_for_credit(link, out, now);
                return;
            }
            let room = usize::try_from(credit).unwrap_or(usize::MAX);
            let Some(front) = self.pending.front_mut() else { break };
            let count = room.min(link.max_payload).min(front.len());
            let rest = front.split_off(count);
            let chunk = std::mem::replace(front, rest);
            self.sent = self.sent.wrapping_add(u32::try_from(count).unwrap_or(u32::MAX));
            self.peer.release(count);
            self.packet(link, out, OP_RW, 0, &chunk);
            if self.pending.front().is_some_and(Vec::is_empty) {
                self.pending.pop_front();
            }
        }
        if self.close_wanted {
            self.shutdown(link, out, SHUTDOWN_BOTH, now);
        }
    }

    pub fn on_packet(
        &mut self,
        link: &Link,
        out: &mut Outbox,
        header: &Header,
        payload: &[u8],
        now: u64,
    ) -> Fate {
        self.peer_allocation = header.buf_alloc;
        self.peer_forwarded = header.fwd_cnt;
        let fate = match header.op {
            OP_RESPONSE => self.on_response(link, out),
            OP_RW => self.on_data(link, out, payload),
            OP_SHUTDOWN => self.on_shutdown(link, out, header.flags),
            OP_RST => self.on_reset(),
            OP_CREDIT_REQUEST => {
                self.packet(link, out, OP_CREDIT_UPDATE, 0, &[]);
                Fate::Keep
            }
            OP_CREDIT_UPDATE => Fate::Keep,
            _ => self.violation(link, out),
        };
        if fate == Fate::Keep {
            if self.credit() > 0 {
                self.credit_asked = None;
            }
            self.flush(link, out, now);
        }
        fate
    }

    fn violation(&mut self, link: &Link, out: &mut Outbox) -> Fate {
        self.packet(link, out, OP_RST, 0, &[]);
        Fate::End { reset: true }
    }

    fn answer(&mut self, outcome: Result<ConnectionKey, VsockError>) -> bool {
        if !self.awaiting_answer {
            return true;
        }
        self.awaiting_answer = false;
        self.peer.answer(outcome)
    }

    fn on_response(&mut self, link: &Link, out: &mut Outbox) -> Fate {
        if self.state != State::Connecting {
            return self.violation(link, out);
        }
        self.state = State::Established;
        if self.answer(Ok(self.key)) { Fate::Keep } else { self.violation(link, out) }
    }

    fn on_data(&mut self, link: &Link, out: &mut Outbox, payload: &[u8]) -> Fate {
        if self.state == State::Connecting || payload.is_empty() {
            return Fate::Keep;
        }
        let length = u32::try_from(payload.len()).unwrap_or(u32::MAX);
        self.received = self.received.wrapping_add(length);
        if self.received.wrapping_sub(self.forwarded) > BUFFER_BYTES {
            return self.violation(link, out);
        }
        self.peer.chunk(Chunk::Data(payload.to_vec()));
        Fate::Keep
    }

    pub fn consumed(&mut self, link: &Link, out: &mut Outbox, bytes: usize) {
        self.forwarded = self.forwarded.wrapping_add(u32::try_from(bytes).unwrap_or(u32::MAX));
        if self.forwarded.wrapping_sub(self.announced) >= BUFFER_BYTES / CREDIT_UPDATE_DIVISOR {
            self.packet(link, out, OP_CREDIT_UPDATE, 0, &[]);
        }
    }

    fn on_shutdown(&mut self, link: &Link, out: &mut Outbox, flags: u32) -> Fate {
        if flags & SHUTDOWN_SEND != 0 && self.peer_shut & SHUTDOWN_SEND == 0 {
            self.peer_shut |= SHUTDOWN_SEND;
            self.peer.chunk(Chunk::Eof);
        }
        if flags & SHUTDOWN_RECEIVE != 0 {
            self.peer_shut |= SHUTDOWN_RECEIVE;
            let dropped: usize = self.pending.drain(..).map(|bytes| bytes.len()).sum();
            self.peer.release(dropped);
        }
        if self.peer_shut == SHUTDOWN_BOTH {
            self.packet(link, out, OP_RST, 0, &[]);
            return Fate::End { reset: false };
        }
        Fate::Keep
    }

    fn on_reset(&mut self) -> Fate {
        if self.state == State::Connecting {
            self.answer(Err(VsockError::Refused(self.key.remote_port)));
            return Fate::End { reset: false };
        }
        let orderly = self.peer_shut & SHUTDOWN_SEND != 0 || self.state == State::Closing;
        Fate::End { reset: !orderly }
    }

    pub fn tick(&mut self, link: &Link, out: &mut Outbox, now: u64) -> Fate {
        let age = now.saturating_sub(self.since);
        match self.state {
            State::Closing if age >= CLOSE_TIMEOUT_MS => self.violation(link, out),
            State::Connecting if age >= self.connect_timeout_ms => {
                self.answer(Err(VsockError::TimedOut));
                self.violation(link, out)
            }
            _ => {
                if self.credit_asked.is_some_and(|asked| now.saturating_sub(asked) >= CREDIT_RETRY_MS) {
                    self.credit_asked = None;
                    self.flush(link, out, now);
                }
                Fate::Keep
            }
        }
    }

    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        let state_deadline = match self.state {
            State::Closing => Some(self.since.saturating_add(CLOSE_TIMEOUT_MS)),
            State::Connecting => Some(self.since.saturating_add(self.connect_timeout_ms)),
            State::Established => None,
        };
        let credit_deadline = self.credit_asked.map(|asked| asked.saturating_add(CREDIT_RETRY_MS));
        [state_deadline, credit_deadline].into_iter().flatten().min()
    }

    pub fn finish(mut self, reset: bool) {
        self.peer.close_window();
        self.answer(Err(VsockError::Gone));
        self.peer.chunk(if reset { Chunk::Reset } else { Chunk::Eof });
    }
}
