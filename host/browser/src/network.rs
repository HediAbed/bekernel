use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use device_net_stack::{ConnId, FlowId, Token};
use host_core::{Handle, NetEvent, NetPlatform, Runtime, SocketId, WispClient, WispHost, unit_interval};

use crate::abi;
use crate::js::Js;
use crate::platform::BrowserPlatform;
use crate::reactor::{self, Event, executor};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocketEvent {
    Message(Vec<u8>),
    Closed,
}

pub type SocketSink = Rc<dyn Fn(SocketId, SocketEvent)>;

type Sockets = Rc<RefCell<HashMap<SocketId, Handle>>>;

pub struct BrowserWisp {
    platform: Rc<BrowserPlatform>,
    sink: SocketSink,
    sockets: Sockets,
}

impl std::fmt::Debug for BrowserWisp {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("BrowserWisp")
    }
}

fn socket_event(own: Handle, event: Event) -> (SocketEvent, bool) {
    if event.failed {
        return (SocketEvent::Closed, true);
    }
    let Some(data) = abi::event_data(event.value()) else { return (SocketEvent::Message(Vec::new()), false) };
    let length = usize::try_from(abi::length_of(data.handle())).unwrap_or_default();
    let mut bytes = vec![0; length];
    if length > 0 {
        abi::copy_to_memory(own, &mut bytes, data.handle(), 0);
    }
    (SocketEvent::Message(bytes), false)
}

impl BrowserWisp {
    #[must_use]
    pub fn new(platform: Rc<BrowserPlatform>, sink: SocketSink) -> Self {
        Self { platform, sink, sockets: Sockets::default() }
    }

    fn socket(&self, socket: SocketId) -> Option<Handle> {
        self.sockets.borrow().get(&socket).copied()
    }
}

impl WispHost for BrowserWisp {
    fn open(&mut self, socket: SocketId, url: &str) -> bool {
        let own = self.platform.own();
        let (tag, events) = reactor::subscribe(move |event| socket_event(own, event));
        let Some(handle) = abi::open_socket(url, tag) else {
            reactor::unsubscribe(tag);
            return false;
        };
        self.sockets.borrow_mut().insert(socket, handle);
        let (sink, sockets) = (Rc::clone(&self.sink), Rc::clone(&self.sockets));
        executor().spawn(async move {
            loop {
                let event = events.next().await;
                let closed = event == SocketEvent::Closed;
                if closed && let Some(handle) = sockets.borrow_mut().remove(&socket) {
                    abi::release(handle);
                }
                sink(socket, event);
                if closed {
                    break;
                }
            }
        });
        true
    }

    fn send(&mut self, socket: SocketId, bytes: &[u8]) {
        if let Some(handle) = self.socket(socket) {
            abi::send_socket(handle, bytes);
        }
    }

    fn close(&mut self, socket: SocketId) {
        if let Some(handle) = self.socket(socket) {
            abi::close_socket(handle);
        }
    }

    fn buffered(&self, socket: SocketId) -> usize {
        self.socket(socket).map_or(0, abi::socket_buffered)
    }

    fn log(&mut self, message: &str) {
        self.platform.log(message);
    }
}

#[derive(Debug)]
pub struct BrowserNet {
    platform: Rc<BrowserPlatform>,
    wisp: WispClient<BrowserWisp>,
}

fn whole_milliseconds(now: f64) -> u64 {
    device_kit::number::exact_u64(now.floor()).unwrap_or_default()
}

impl BrowserNet {
    #[must_use]
    pub fn new(platform: &Rc<BrowserPlatform>, urls: Vec<String>, sink: SocketSink) -> Self {
        let host = BrowserWisp::new(Rc::clone(platform), sink);
        Self { platform: Rc::clone(platform), wisp: WispClient::new(host, urls) }
    }

    pub fn socket_event(&mut self, socket: SocketId, event: SocketEvent) {
        let now = whole_milliseconds(abi::monotonic());
        match event {
            SocketEvent::Message(bytes) => self.wisp.socket_message(socket, &bytes, now),
            SocketEvent::Closed => self.wisp.socket_closed(socket, now),
        }
    }
}

impl NetPlatform for BrowserNet {
    fn now_ms(&mut self) -> f64 {
        abi::monotonic()
    }

    fn random(&mut self) -> Option<f64> {
        let mut bytes = [0_u8; size_of::<u64>()];
        self.platform.random(&mut bytes);
        Some(unit_interval(u64::from_le_bytes(bytes)))
    }

    fn log(&mut self, message: &str) {
        self.platform.log(message);
    }

    fn tcp_connect(&mut self, conn: ConnId, host: &str, port: u16) {
        let now = whole_milliseconds(abi::monotonic());
        self.wisp.tcp_connect(conn, host, port, now);
    }

    fn tcp_write(&mut self, conn: ConnId, data: &[u8]) {
        self.wisp.tcp_write(conn, data);
    }

    fn tcp_end(&mut self, _conn: ConnId) {}

    fn tcp_destroy(&mut self, conn: ConnId) {
        self.wisp.tcp_destroy(conn);
    }

    fn tcp_pause(&mut self, _conn: ConnId) {}

    fn tcp_resume(&mut self, _conn: ConnId) {}

    fn tcp_buffered(&mut self, conn: ConnId) -> u32 {
        u32::try_from(self.wisp.tcp_buffered(conn)).unwrap_or(u32::MAX)
    }

    fn udp_open(&mut self, flow: FlowId, host: &str, port: u16) {
        let now = whole_milliseconds(abi::monotonic());
        self.wisp.udp_open(flow, host, port, now);
    }

    fn udp_send(&mut self, flow: FlowId, data: &[u8]) {
        self.wisp.udp_send(flow, data);
    }

    fn udp_close(&mut self, flow: FlowId) {
        self.wisp.udp_close(flow);
    }

    fn lookup(&mut self, token: Token, name: &str) {
        self.wisp.lookup(token, name);
    }

    fn destroy_sockets(&mut self) {
        self.wisp.close();
    }

    fn take_events(&mut self) -> Vec<NetEvent> {
        self.wisp.take_events()
    }

    fn next_deadline_in(&self, now: f64) -> Option<u64> {
        self.wisp.next_deadline_in(whole_milliseconds(now))
    }

    fn expire(&mut self, now: f64) {
        self.wisp.expire(whole_milliseconds(now));
    }
}
