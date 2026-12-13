use std::collections::HashMap;

use super::connection::{Connection, Fate, Link, Outbox};
use super::peer::{ConnectionKey, Peer};
use super::wire::{HEADER_BYTES, HOST_CID, Header, OP_REQUEST, OP_RST, TYPE_STREAM};

const FIRST_HOST_PORT: u32 = 49152;
const LAST_PORT: u32 = 0xffff_fffe;
const DEFAULT_MAX_PAYLOAD: usize = 16384;
const MAX_PAYLOAD_LIMIT: usize = 65536;
const DEFAULT_GUEST_CID: u64 = 3;

pub type Listener<P> = Box<dyn FnMut(ConnectionKey) -> P>;

pub struct Endpoint<P> {
    link: Link,
    connections: HashMap<ConnectionKey, Connection<P>>,
    listeners: HashMap<u32, Listener<P>>,
    next_port: u32,
    outbox: Outbox,
    down: bool,
}

impl<P> std::fmt::Debug for Endpoint<P> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Endpoint")
    }
}

fn after(port: u32) -> u32 {
    if port >= LAST_PORT { FIRST_HOST_PORT } else { port + 1 }
}

impl<P: Peer> Default for Endpoint<P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<P: Peer> Endpoint<P> {
    #[must_use]
    pub fn new() -> Self {
        Self {
            link: Link { guest_cid: DEFAULT_GUEST_CID, max_payload: DEFAULT_MAX_PAYLOAD },
            connections: HashMap::new(),
            listeners: HashMap::new(),
            next_port: FIRST_HOST_PORT,
            outbox: Vec::new(),
            down: false,
        }
    }

    pub fn listen(&mut self, port: u32, listener: Listener<P>) {
        self.listeners.insert(port, listener);
    }

    pub fn device_ready(&mut self, guest_cid: u32, receive_max: u32) {
        self.link.guest_cid = u64::from(guest_cid);
        let room = usize::try_from(receive_max).unwrap_or(0);
        if room > HEADER_BYTES {
            self.link.max_payload = (room - HEADER_BYTES).min(MAX_PAYLOAD_LIMIT);
        }
    }

    pub fn take_outbox(&mut self) -> Outbox {
        std::mem::take(&mut self.outbox)
    }

    #[cfg(test)]
    #[must_use]
    pub fn guest_cid(&self) -> u64 {
        self.link.guest_cid
    }

    #[cfg(test)]
    #[must_use]
    pub fn connection_count(&self) -> usize {
        self.connections.len()
    }

    fn free_port(&mut self, remote_port: u32) -> u32 {
        let mut local = self.next_port;
        while self.listeners.contains_key(&local)
            || self.connections.contains_key(&ConnectionKey { local_port: local, remote_port })
        {
            local = after(local);
        }
        self.next_port = after(local);
        local
    }

    pub fn connect(&mut self, port: u32, timeout_ms: u64, peer: P, now: u64) {
        if self.down {
            return;
        }
        let key = ConnectionKey { local_port: self.free_port(port), remote_port: port };
        let mut connection = Connection::outgoing(key, peer, timeout_ms, now);
        connection.request(&self.link, &mut self.outbox);
        self.connections.insert(key, connection);
    }

    pub fn write(&mut self, key: ConnectionKey, bytes: Vec<u8>, now: u64) {
        if self.down {
            return;
        }
        if let Some(connection) = self.connections.get_mut(&key) {
            connection.queue_write(&self.link, &mut self.outbox, bytes, now);
        }
    }

    pub fn consumed(&mut self, key: ConnectionKey, bytes: usize) {
        if self.down {
            return;
        }
        if let Some(connection) = self.connections.get_mut(&key) {
            connection.consumed(&self.link, &mut self.outbox, bytes);
        }
    }

    pub fn close(&mut self, key: ConnectionKey, now: u64) {
        if self.down {
            return;
        }
        let fate = self
            .connections
            .get_mut(&key)
            .map(|connection| connection.close(&self.link, &mut self.outbox, now));
        self.settle(key, fate);
    }

    fn settle(&mut self, key: ConnectionKey, fate: Option<Fate>) {
        if let Some(Fate::End { reset }) = fate
            && let Some(connection) = self.connections.remove(&key)
        {
            connection.finish(reset);
        }
    }

    pub fn receive(&mut self, packet: &[u8], now: u64) {
        let Some(header) = Header::decode(packet) else { return };
        let payload = &packet[HEADER_BYTES..];
        if self.down || header.dst_cid != HOST_CID || usize::try_from(header.length) != Ok(payload.len()) {
            return;
        }
        if header.kind != TYPE_STREAM {
            self.refuse(&header);
            return;
        }
        let key = ConnectionKey { local_port: header.dst_port, remote_port: header.src_port };
        match self.connections.get_mut(&key) {
            Some(connection) if header.op == OP_REQUEST => {
                connection.packet(&self.link, &mut self.outbox, OP_RST, 0, &[]);
                self.settle(key, Some(Fate::End { reset: true }));
            }
            Some(connection) => {
                let fate = connection.on_packet(&self.link, &mut self.outbox, &header, payload, now);
                self.settle(key, Some(fate));
            }
            None => self.accept_request(key, &header, now),
        }
    }

    fn accept_request(&mut self, key: ConnectionKey, header: &Header, now: u64) {
        let Some(listener) = self.listeners.get_mut(&header.dst_port).filter(|_| header.op == OP_REQUEST)
        else {
            self.refuse(header);
            return;
        };
        let peer = listener(key);
        let mut connection = Connection::accepted(key, peer, now);
        connection.accept_request(&self.link, &mut self.outbox, header);
        self.connections.insert(key, connection);
    }

    fn refuse(&mut self, header: &Header) {
        if header.op == OP_RST {
            return;
        }
        let reset = Header {
            src_cid: HOST_CID,
            dst_cid: header.src_cid,
            src_port: header.dst_port,
            dst_port: header.src_port,
            length: 0,
            kind: header.kind,
            op: OP_RST,
            flags: 0,
            buf_alloc: 0,
            fwd_cnt: 0,
        };
        self.outbox.push(reset.encode(&[]));
    }

    pub fn tick(&mut self, now: u64) {
        let keys: Vec<ConnectionKey> = self.connections.keys().copied().collect();
        for key in keys {
            let fate = self
                .connections
                .get_mut(&key)
                .map(|connection| connection.tick(&self.link, &mut self.outbox, now));
            self.settle(key, fate);
        }
    }

    #[must_use]
    pub fn next_deadline(&self) -> Option<u64> {
        self.connections.values().filter_map(Connection::deadline).min()
    }

    pub fn shutdown(&mut self) {
        self.down = true;
        self.listeners.clear();
        for (_, connection) in self.connections.drain() {
            connection.finish(true);
        }
    }
}
