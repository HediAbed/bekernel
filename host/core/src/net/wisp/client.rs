use std::collections::{BTreeMap, HashMap};

use device_net_stack::{CloseCause, ConnId, FlowId, LookupResult, Token};

use super::addresses::{FakeAddressBook, ipv4_number, is_ipv4};
use super::protocol::{
    CLOSE_BLOCKED, CLOSE_CONNECTION_REFUSED, CLOSE_INVALID_INFO, CLOSE_VOLUNTARY, PACKET_CLOSE,
    PACKET_CONTINUE, PACKET_DATA, STREAM_TCP, STREAM_UDP, close_reason, close_reason_text, continue_credit,
    decode, encode_close, encode_connect, encode_data,
};
use super::stream::{Owner, Stream, StreamError, UDP_SOCKET_HIGH_WATER};
use crate::net::event::NetEvent;

pub type SocketId = u32;

const RETRY_MS: u64 = 5000;
const HANDSHAKE_TIMEOUT_MS: u64 = 10000;
const UNAVAILABLE: &str = "wisp server unavailable";
const CONNECTION_CLOSED: &str = "wisp connection closed";
const UDP_REFUSED: &str = "[net] the backend refused a UDP stream and may not support UDP";

pub trait WispHost {
    fn open(&mut self, socket: SocketId, url: &str) -> bool;
    fn send(&mut self, socket: SocketId, bytes: &[u8]);
    fn close(&mut self, socket: SocketId);
    fn buffered(&self, socket: SocketId) -> usize;
    fn log(&mut self, message: &str);
}

#[derive(Debug)]
struct Handshake {
    sockets: Vec<(SocketId, String)>,
    pending: usize,
    started: u64,
    deadline: u64,
}

#[derive(Debug)]
struct Waiting {
    stream: u32,
    kind: u8,
    name: String,
    port: u16,
}

#[derive(Debug)]
pub struct WispClient<H> {
    host: H,
    urls: Vec<String>,
    streams: BTreeMap<u32, Stream>,
    tcp: HashMap<ConnId, u32>,
    udp: HashMap<FlowId, u32>,
    addresses: FakeAddressBook,
    active: Option<SocketId>,
    handshake: Option<Handshake>,
    waiting: Vec<Waiting>,
    failed_at: Option<u64>,
    warned: bool,
    udp_warned: bool,
    initial_credit: u32,
    next_stream: u32,
    next_socket: SocketId,
    pumps: Vec<u32>,
    events: Vec<NetEvent>,
}

impl<H: WispHost> WispClient<H> {
    #[must_use]
    pub fn new(host: H, urls: Vec<String>) -> Self {
        Self {
            host,
            urls,
            streams: BTreeMap::new(),
            tcp: HashMap::new(),
            udp: HashMap::new(),
            addresses: FakeAddressBook::new(),
            active: None,
            handshake: None,
            waiting: Vec::new(),
            failed_at: None,
            warned: false,
            udp_warned: false,
            initial_credit: 0,
            next_stream: 1,
            next_socket: 1,
            pumps: Vec::new(),
            events: Vec::new(),
        }
    }

    pub fn host(&mut self) -> &mut H {
        &mut self.host
    }

    pub fn tcp_connect(&mut self, conn: ConnId, name: &str, port: u16, now: u64) {
        self.destroy_owner(Owner::Tcp(conn));
        let stream = self.open_stream(Owner::Tcp(conn), STREAM_TCP, name, port, now);
        self.tcp.insert(conn, stream);
    }

    pub fn udp_open(&mut self, flow: FlowId, name: &str, port: u16, now: u64) {
        self.destroy_owner(Owner::Udp(flow));
        let stream = self.open_stream(Owner::Udp(flow), STREAM_UDP, name, port, now);
        self.udp.insert(flow, stream);
    }

    pub fn tcp_write(&mut self, conn: ConnId, data: &[u8]) {
        let Some(id) = self.tcp.get(&conn).copied() else { return };
        let Some(stream) = self.streams.get_mut(&id) else { return };
        stream.queue_stream(data);
        if !stream.scheduled {
            stream.scheduled = true;
            self.pumps.push(id);
        }
    }

    #[must_use]
    pub fn tcp_buffered(&self, conn: ConnId) -> usize {
        self.tcp.get(&conn).and_then(|id| self.streams.get(id)).map_or(0, |stream| stream.buffered)
    }

    pub fn udp_send(&mut self, flow: FlowId, data: &[u8]) {
        let Some(id) = self.udp.get(&flow).copied() else { return };
        let Some(stream) = self.streams.get_mut(&id) else { return };
        match self.active.filter(|_| stream.open) {
            Some(socket) => {
                if self.host.buffered(socket) < UDP_SOCKET_HIGH_WATER {
                    self.host.send(socket, &encode_data(id, &[data.to_vec()]));
                }
            }
            None => stream.queue_datagram(data.to_vec()),
        }
    }

    pub fn tcp_destroy(&mut self, conn: ConnId) {
        self.destroy_owner(Owner::Tcp(conn));
    }

    pub fn udp_close(&mut self, flow: FlowId) {
        self.destroy_owner(Owner::Udp(flow));
    }

    pub fn lookup(&mut self, token: Token, name: &str) {
        let address = if is_ipv4(name) { name.to_owned() } else { self.addresses.address_of(name) };
        let result = LookupResult::Addresses(vec![ipv4_number(&address)]);
        self.events.push(NetEvent::LookupDone(token, result));
    }

    pub fn take_events(&mut self) -> Vec<NetEvent> {
        self.run_pumps();
        std::mem::take(&mut self.events)
    }

    #[must_use]
    pub fn next_deadline_in(&self, now: u64) -> Option<u64> {
        self.handshake.as_ref().map(|handshake| handshake.deadline.saturating_sub(now))
    }

    pub fn expire(&mut self, now: u64) {
        if self.handshake.as_ref().is_some_and(|handshake| now >= handshake.deadline) {
            self.fail(now);
        }
    }

    pub fn close(&mut self) {
        if let Some(socket) = self.active {
            self.host.close(socket);
        } else if let Some(handshake) = &self.handshake {
            for (socket, _) in &handshake.sockets {
                self.host.close(*socket);
            }
        }
    }

    pub fn socket_message(&mut self, socket: SocketId, bytes: &[u8], now: u64) {
        if self.active == Some(socket) {
            self.on_packet(bytes);
            return;
        }
        let Some(credit) = continue_credit(bytes) else { return };
        self.settle_handshake(socket, credit, now);
    }

    pub fn socket_closed(&mut self, socket: SocketId, now: u64) {
        if self.active == Some(socket) {
            self.lost();
            return;
        }
        let Some(handshake) = self.handshake.as_mut() else { return };
        if handshake.sockets.iter().all(|(candidate, _)| *candidate != socket) {
            return;
        }
        handshake.pending = handshake.pending.saturating_sub(1);
        if handshake.pending == 0 {
            self.fail(now);
        }
    }

    fn destroy_owner(&mut self, owner: Owner) {
        let id = match owner {
            Owner::Tcp(conn) => self.tcp.remove(&conn),
            Owner::Udp(flow) => self.udp.remove(&flow),
        };
        let Some(id) = id else { return };
        let Some(stream) = self.streams.remove(&id) else { return };
        if let (true, Some(socket)) = (stream.open, self.active) {
            self.host.send(socket, &encode_close(id));
        }
    }

    fn name_for(&mut self, host: &str) -> String {
        if !is_ipv4(host) {
            return host.to_owned();
        }
        let address = ipv4_number(host);
        let name = self.addresses.name_of(address).unwrap_or(host).to_owned();
        if name != host {
            self.addresses.touch(&name, address);
        }
        name
    }

    fn open_stream(&mut self, owner: Owner, kind: u8, host: &str, port: u16, now: u64) -> u32 {
        let id = self.next_stream;
        self.next_stream += 1;
        let name = self.name_for(host);
        self.streams.insert(id, Stream::new(owner));
        if self.active.is_some() {
            self.start(id, kind, &name, port);
            return id;
        }
        self.waiting.push(Waiting { stream: id, kind, name, port });
        if self.handshake.is_none() {
            if self.recently_failed(now) {
                self.reject_waiting();
            } else {
                self.begin_handshake(now);
            }
        }
        id
    }

    fn recently_failed(&self, now: u64) -> bool {
        self.failed_at.is_some_and(|failed| now.saturating_sub(failed) < RETRY_MS)
    }

    fn start(&mut self, id: u32, kind: u8, name: &str, port: u16) {
        let (Some(socket), Some(stream)) = (self.active, self.streams.get_mut(&id)) else { return };
        self.host.send(socket, &encode_connect(id, kind, name, port));
        stream.credit = self.initial_credit;
        stream.open = true;
        if let Owner::Tcp(conn) = stream.owner {
            self.events.push(NetEvent::TcpConnected(conn));
        }
        self.pump(id);
    }

    fn begin_handshake(&mut self, now: u64) {
        let urls = self.urls.clone();
        self.handshake = Some(Handshake {
            sockets: Vec::new(),
            pending: urls.len(),
            started: now,
            deadline: now.saturating_add(HANDSHAKE_TIMEOUT_MS),
        });
        for url in urls {
            let socket = self.next_socket;
            self.next_socket += 1;
            if self.host.open(socket, &url) {
                if let Some(handshake) = self.handshake.as_mut() {
                    handshake.sockets.push((socket, url));
                }
            } else if let Some(handshake) = self.handshake.as_mut() {
                handshake.pending = handshake.pending.saturating_sub(1);
                if handshake.pending == 0 {
                    self.fail(now);
                    return;
                }
            }
        }
    }

    fn settle_handshake(&mut self, socket: SocketId, credit: u32, now: u64) {
        let Some(handshake) = self.handshake.take() else { return };
        let Some((_, url)) = handshake.sockets.iter().find(|(candidate, _)| *candidate == socket) else {
            self.handshake = Some(handshake);
            return;
        };
        self.initial_credit = credit;
        self.active = Some(socket);
        self.warned = false;
        for (other, _) in handshake.sockets.iter().filter(|(candidate, _)| *candidate != socket) {
            self.host.close(*other);
        }
        let took = now.saturating_sub(handshake.started);
        self.host.log(&format!("[net] wisp connected: {url} (handshake {took} ms, buffer {credit} packets)"));
        for waiting in std::mem::take(&mut self.waiting) {
            self.start(waiting.stream, waiting.kind, &waiting.name, waiting.port);
        }
    }

    fn fail(&mut self, now: u64) {
        let Some(handshake) = self.handshake.take() else { return };
        for (socket, _) in &handshake.sockets {
            self.host.close(*socket);
        }
        self.failed_at = Some(now);
        self.warn_offline();
        self.reject_waiting();
    }

    fn reject_waiting(&mut self) {
        for waiting in std::mem::take(&mut self.waiting) {
            self.close_stream(waiting.stream, Some(StreamError::plain(UNAVAILABLE)));
        }
    }

    fn warn_offline(&mut self) {
        if self.warned {
            return;
        }
        self.warned = true;
        let noun = if self.urls.len() > 1 { "servers" } else { "server" };
        let message =
            format!("[net] wisp {noun} {} unavailable; guest network offline", self.urls.join(", "));
        self.host.log(&message);
    }

    fn lost(&mut self) {
        self.active = None;
        self.host.log("[net] wisp connection closed");
        let open: Vec<u32> = self.streams.keys().copied().collect();
        for id in open {
            self.close_stream(id, Some(StreamError::plain(CONNECTION_CLOSED)));
        }
    }

    fn close_stream(&mut self, id: u32, error: Option<StreamError>) {
        let Some(stream) = self.streams.remove(&id) else { return };
        let event = match stream.owner {
            Owner::Tcp(conn) => NetEvent::TcpClosed(conn, error.map(|error| error.message)),
            Owner::Udp(flow) => NetEvent::UdpClosed(flow, cause_of(error)),
        };
        self.events.push(event);
    }

    fn on_packet(&mut self, bytes: &[u8]) {
        let Some(packet) = decode(bytes) else { return };
        let id = packet.stream;
        let Some(stream) = self.streams.get_mut(&id) else { return };
        match packet.kind {
            PACKET_DATA => {
                let data = packet.body.to_vec();
                self.events.push(match stream.owner {
                    Owner::Tcp(conn) => NetEvent::TcpData(conn, data),
                    Owner::Udp(flow) => NetEvent::UdpMessage(flow, data),
                });
            }
            PACKET_CONTINUE => {
                if let Some(credit) = continue_credit(bytes) {
                    stream.credit = credit;
                    self.pump(id);
                }
            }
            PACKET_CLOSE => self.on_close(id, bytes),
            _ => {}
        }
    }

    fn on_close(&mut self, id: u32, bytes: &[u8]) {
        let reason = close_reason(bytes);
        if reason == CLOSE_VOLUNTARY {
            self.close_stream(id, None);
            return;
        }
        let error = StreamError {
            message: format!("wisp: {}", close_reason_text(reason)),
            refused: reason == CLOSE_CONNECTION_REFUSED,
        };
        let proxy_refused = reason == CLOSE_INVALID_INFO || reason == CLOSE_BLOCKED;
        let udp = self.streams.get(&id).is_some_and(|stream| matches!(stream.owner, Owner::Udp(_)));
        if udp && proxy_refused && !self.udp_warned {
            self.udp_warned = true;
            self.host.log(UDP_REFUSED);
        }
        self.close_stream(id, Some(error));
    }

    fn run_pumps(&mut self) {
        for id in std::mem::take(&mut self.pumps) {
            self.pump(id);
        }
    }

    fn pump(&mut self, id: u32) {
        let Some(stream) = self.streams.get_mut(&id) else { return };
        stream.scheduled = false;
        let Some(socket) = self.active.filter(|_| stream.open) else { return };
        if let Owner::Udp(_) = stream.owner {
            for datagram in stream.take_datagrams() {
                self.host.send(socket, &encode_data(id, &[datagram]));
            }
            return;
        }
        let before = stream.buffered;
        while stream.has_credit_and_data() {
            self.host.send(socket, &stream.next_packet(id));
        }
        if stream.buffered < before
            && let Owner::Tcp(conn) = stream.owner
        {
            self.events.push(NetEvent::TcpDrained(conn));
        }
    }
}

fn cause_of(error: Option<StreamError>) -> CloseCause {
    match error {
        None => CloseCause::Clean,
        Some(error) if error.refused => CloseCause::Refused,
        Some(error) => CloseCause::Failed(error.message),
    }
}
