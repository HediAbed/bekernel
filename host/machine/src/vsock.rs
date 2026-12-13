use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use host_browser::{Answer, BrowserPlatform};
use host_core::{
    CLIPBOARD_PORT, Chunk, ClipboardLink, ConnectionKey, Effect, IRQ_VSOCK, Peer, Runtime, Sending,
    SessionId, VsockError, VsockHostDevice,
};

use crate::alarm::Alarm;
use crate::machine::Machine;
use crate::wait::wait_then;

const APPLY_WAIT_MS: u64 = 2000;
const SENT: u32 = 0;
const TOO_MANY: &str = "[clipboard] too many connections, refusing one";
const NO_TEXT: &str = "";

enum Inbound {
    Chunk(SessionId, Chunk),
    Refused(ConnectionKey),
}

#[derive(Default)]
struct Shared {
    link: ClipboardLink,
    keys: HashMap<SessionId, ConnectionKey>,
    inbox: VecDeque<Inbound>,
}

struct LocalPeer {
    shared: Rc<RefCell<Shared>>,
    session: Option<SessionId>,
}

impl Peer for LocalPeer {
    fn chunk(&mut self, chunk: Chunk) {
        if let Some(session) = self.session {
            self.shared.borrow_mut().inbox.push_back(Inbound::Chunk(session, chunk));
        }
    }

    fn release(&mut self, _bytes: usize) {}

    fn close_window(&mut self) {}

    fn answer(&mut self, _outcome: Result<ConnectionKey, VsockError>) -> bool {
        true
    }
}

#[derive(Clone)]
pub struct ClipboardCallbacks {
    pub text: Answer,
    pub sent: Answer,
}

#[derive(Debug)]
struct Waiter {
    id: u32,
    session: SessionId,
    upto: u64,
    deadline: u64,
}

pub struct VsockPort {
    platform: Rc<BrowserPlatform>,
    device: VsockHostDevice<LocalPeer>,
    shared: Rc<RefCell<Shared>>,
    waiters: Vec<Waiter>,
    callbacks: Option<ClipboardCallbacks>,
    alarm: Alarm,
}

impl std::fmt::Debug for VsockPort {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("VsockPort")
    }
}

fn listener(shared: &Rc<RefCell<Shared>>) -> host_core::Listener<LocalPeer> {
    let shared = Rc::clone(shared);
    Box::new(move |key| {
        let mut state = shared.borrow_mut();
        let session = state.link.admit();
        match session {
            Some(session) => {
                state.keys.insert(session, key);
            }
            None => state.inbox.push_back(Inbound::Refused(key)),
        }
        LocalPeer { shared: Rc::clone(&shared), session }
    })
}

impl VsockPort {
    #[must_use]
    pub fn new(platform: &Rc<BrowserPlatform>) -> Self {
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut device = VsockHostDevice::default();
        device.listen(CLIPBOARD_PORT, listener(&shared));
        Self {
            platform: Rc::clone(platform),
            device,
            shared,
            waiters: Vec::new(),
            callbacks: None,
            alarm: Alarm::default(),
        }
    }

    pub fn enable_clipboard(&mut self, callbacks: ClipboardCallbacks) {
        self.callbacks = Some(callbacks);
    }

    pub fn init(&mut self, guest_cid: u32, receive_max: u32) -> i32 {
        self.device.init(guest_cid, receive_max)
    }

    pub fn send(&mut self, header: u64, payload: u64, length: u32) -> i32 {
        let mut host = self.platform.host(Some(IRQ_VSOCK));
        let now = self.platform.monotonic_ms();
        let status = self.device.send(&mut host, header, payload, length, now);
        self.settle(now);
        status
    }

    #[must_use]
    pub fn rx_len(&self) -> i32 {
        self.device.rx_len()
    }

    pub fn recv(&mut self, buffer: u64, max: u32) -> i32 {
        let mut host = self.platform.host(Some(IRQ_VSOCK));
        self.device.recv(&mut host, buffer, max)
    }

    pub fn send_text(&mut self, id: u32, text: &str) {
        let now = self.platform.monotonic_ms();
        let sending = self.shared.borrow_mut().link.send(text);
        match sending {
            Ok(Sending::Held) => self.answer(id, NO_TEXT),
            Ok(Sending::Written { session, upto, frame }) => {
                self.transmit(session, frame, now);
                self.waiters.push(Waiter { id, session, upto, deadline: now.saturating_add(APPLY_WAIT_MS) });
            }
            Err(error) => self.answer(id, &error.to_string()),
        }
        self.settle(now);
    }

    pub fn wake(&mut self) {
        self.alarm.fired();
        let now = self.platform.monotonic_ms();
        let mut host = self.platform.host(Some(IRQ_VSOCK));
        self.device.tick(&mut host, now);
        self.settle(now);
    }

    pub fn shutdown(&mut self) {
        self.device.shutdown();
        let now = self.platform.monotonic_ms();
        self.settle(now);
    }

    fn settle(&mut self, now: u64) {
        self.pump(now);
        self.release_waiters(now);
        self.schedule(now);
    }

    fn pump(&mut self, now: u64) {
        loop {
            let next = self.shared.borrow_mut().inbox.pop_front();
            let Some(event) = next else { return };
            match event {
                Inbound::Chunk(session, chunk) => self.on_chunk(session, chunk, now),
                Inbound::Refused(key) => {
                    self.platform.log(TOO_MANY);
                    self.close(key, now);
                }
            }
        }
    }

    fn on_chunk(&mut self, session: SessionId, chunk: Chunk, now: u64) {
        let Some(key) = self.shared.borrow().keys.get(&session).copied() else { return };
        match chunk {
            Chunk::Data(bytes) => {
                let mut effects = Vec::new();
                let alive = self.shared.borrow_mut().link.receive(session, &bytes, &mut effects);
                self.perform(effects, now);
                let mut host = self.platform.host(Some(IRQ_VSOCK));
                self.device.consumed(&mut host, key, bytes.len());
                if !alive {
                    self.end(session, key, now);
                }
            }
            Chunk::Eof | Chunk::Reset => self.end(session, key, now),
        }
    }

    fn end(&mut self, session: SessionId, key: ConnectionKey, now: u64) {
        {
            let mut shared = self.shared.borrow_mut();
            shared.link.end(session);
            shared.keys.remove(&session);
        }
        self.close(key, now);
    }

    fn close(&mut self, key: ConnectionKey, now: u64) {
        let mut host = self.platform.host(Some(IRQ_VSOCK));
        self.device.close(&mut host, key, now);
    }

    fn transmit(&mut self, session: SessionId, bytes: Vec<u8>, now: u64) {
        let Some(key) = self.shared.borrow().keys.get(&session).copied() else { return };
        let mut host = self.platform.host(Some(IRQ_VSOCK));
        self.device.write(&mut host, key, bytes, now);
    }

    fn perform(&mut self, effects: Vec<Effect>, now: u64) {
        for effect in effects {
            match effect {
                Effect::Write { session, bytes } => self.transmit(session, bytes, now),
                Effect::Close { session } => {
                    let key = self.shared.borrow().keys.get(&session).copied();
                    if let Some(key) = key {
                        self.close(key, now);
                    }
                }
                Effect::Text(text) => self.deliver_text(&text),
                Effect::Log(line) => self.platform.log(&line),
            }
        }
    }

    fn deliver_text(&self, text: &str) {
        if let Some(callbacks) = &self.callbacks {
            (callbacks.text)(SENT, text);
        }
    }

    fn answer(&self, id: u32, error: &str) {
        if let Some(callbacks) = &self.callbacks {
            (callbacks.sent)(id, error);
        }
    }

    fn release_waiters(&mut self, now: u64) {
        let waiting = std::mem::take(&mut self.waiters);
        for waiter in waiting {
            let applied = self.shared.borrow().link.is_applied(waiter.session, waiter.upto);
            if applied || now >= waiter.deadline {
                self.answer(waiter.id, NO_TEXT);
            } else {
                self.waiters.push(waiter);
            }
        }
    }

    fn schedule(&mut self, now: u64) {
        let waiting = self.waiters.iter().map(|waiter| waiter.deadline).min();
        let wanted = [self.device.next_deadline(), waiting].into_iter().flatten().min();
        if let Some(deadline) = self.alarm.request(wanted) {
            wait_then(&self.platform, deadline.saturating_sub(now), Machine::vsock_wake);
        }
    }
}
