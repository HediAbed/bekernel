use std::cell::RefCell;
use std::rc::Rc;

use device_kit::fake::FakeHost;
use device_net_stack::{ConnId, FlowId, LookupResult, Token};

use super::{NetDevice, NetEvent, NetPlatform};

const MEMORY_BYTES: usize = 65536;
const FRAME_AT: u64 = 4096;
const REPLY_AT: u64 = 32768;
const GATEWAY: u32 = 0x0a00_0202;
const GUEST: u32 = 0x0a00_020f;
const DNS: u32 = 0x0a00_0203;
const GUEST_MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
const GATEWAY_MAC: [u8; 6] = [0x52, 0x55, 0x0a, 0x00, 0x02, 0x02];
const ETHERNET_BYTES: usize = 14;
const FAKE_ADDRESS: u32 = 0xc612_0001;
const DNS_PORT: u16 = 53;
const SOURCE_PORT: u16 = 40000;
const REMOTE: u32 = 0x5db8_d822;
const REMOTE_PORT: u16 = 9999;

#[derive(Default)]
struct World {
    lookups: Vec<(Token, String)>,
    events: Vec<NetEvent>,
    logs: Vec<String>,
    connects: Vec<(ConnId, String, u16)>,
    clock: f64,
    destroyed: bool,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<World>>);

impl NetPlatform for Fake {
    fn now_ms(&mut self) -> f64 {
        self.0.borrow().clock
    }

    fn random(&mut self) -> Option<f64> {
        Some(0.5)
    }

    fn log(&mut self, message: &str) {
        self.0.borrow_mut().logs.push(message.to_owned());
    }

    fn tcp_connect(&mut self, conn: ConnId, host: &str, port: u16) {
        self.0.borrow_mut().connects.push((conn, host.to_owned(), port));
    }

    fn tcp_write(&mut self, _conn: ConnId, _data: &[u8]) {}

    fn tcp_end(&mut self, _conn: ConnId) {}

    fn tcp_destroy(&mut self, _conn: ConnId) {}

    fn tcp_pause(&mut self, _conn: ConnId) {}

    fn tcp_resume(&mut self, _conn: ConnId) {}

    fn tcp_buffered(&mut self, _conn: ConnId) -> u32 {
        0
    }

    fn udp_open(&mut self, _flow: FlowId, _host: &str, _port: u16) {}

    fn udp_send(&mut self, _flow: FlowId, _data: &[u8]) {}

    fn udp_close(&mut self, _flow: FlowId) {}

    fn lookup(&mut self, token: Token, name: &str) {
        self.0.borrow_mut().lookups.push((token, name.to_owned()));
    }

    fn destroy_sockets(&mut self) {
        self.0.borrow_mut().destroyed = true;
    }

    fn take_events(&mut self) -> Vec<NetEvent> {
        std::mem::take(&mut self.0.borrow_mut().events)
    }
}

fn checksum(bytes: &[u8]) -> u16 {
    let mut sum: u32 = bytes
        .chunks(2)
        .map(|pair| u32::from(pair[0]) << 8 | u32::from(pair.get(1).copied().unwrap_or(0)))
        .sum();
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !u16::try_from(sum).unwrap()
}

fn ethernet(kind: u16, payload: &[u8]) -> Vec<u8> {
    [&GATEWAY_MAC[..], &GUEST_MAC[..], &kind.to_be_bytes()[..], payload].concat()
}

fn ip_packet(protocol: u8, destination: u32, payload: &[u8]) -> Vec<u8> {
    let mut header = vec![0x45, 0, 0, 0, 0, 1, 0x40, 0, 64, protocol, 0, 0];
    header.extend(GUEST.to_be_bytes());
    header.extend(destination.to_be_bytes());
    let total = u16::try_from(header.len() + payload.len()).unwrap();
    header[2..4].copy_from_slice(&total.to_be_bytes());
    let sum = checksum(&header);
    header[10..12].copy_from_slice(&sum.to_be_bytes());
    [header, payload.to_vec()].concat()
}

fn arp_request(target: u32) -> Vec<u8> {
    let mut body = vec![0, 1, 8, 0, 6, 4, 0, 1];
    body.extend(GUEST_MAC);
    body.extend(GUEST.to_be_bytes());
    body.extend([0; 6]);
    body.extend(target.to_be_bytes());
    ethernet(0x0806, &body)
}

fn udp_frame(destination: u32, port: u16, message: &[u8]) -> Vec<u8> {
    let length = u16::try_from(8 + message.len()).unwrap();
    let mut datagram =
        [&SOURCE_PORT.to_be_bytes()[..], &port.to_be_bytes(), &length.to_be_bytes(), &[0, 0]].concat();
    datagram.extend(message);
    ethernet(0x0800, &ip_packet(17, destination, &datagram))
}

fn dns_query(name: &str) -> Vec<u8> {
    let mut message = vec![0x12, 0x34, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in name.split('.') {
        message.push(u8::try_from(label.len()).unwrap());
        message.extend(label.as_bytes());
    }
    message.extend([0, 0, 1, 0, 1]);
    udp_frame(DNS, DNS_PORT, &message)
}

struct Rig {
    device: NetDevice<Fake>,
    host: FakeHost,
    world: Rc<RefCell<World>>,
}

fn rig() -> Rig {
    let fake = Fake::default();
    let world = Rc::clone(&fake.0);
    let mut host = FakeHost::with_memory(MEMORY_BYTES);
    let mut device = NetDevice::new(fake);
    assert_eq!(device.init(&mut host, FRAME_AT), 0);
    Rig { device, host, world }
}

fn transmit(rig: &mut Rig, frame: &[u8]) -> i64 {
    let at = usize::try_from(FRAME_AT).unwrap();
    rig.host.memory[at..at + frame.len()].copy_from_slice(frame);
    rig.device.send(&mut rig.host, FRAME_AT, i64::try_from(frame.len()).unwrap())
}

fn receive(rig: &mut Rig) -> Vec<u8> {
    let length = rig.device.rx_len();
    assert_eq!(rig.device.recv(&mut rig.host, REPLY_AT, length), length);
    let at = usize::try_from(REPLY_AT).unwrap();
    rig.host.memory[at..at + usize::try_from(length).unwrap()].to_vec()
}

#[test]
fn init_gives_the_guest_its_mac() {
    let rig = rig();
    let at = usize::try_from(FRAME_AT).unwrap();
    assert_eq!(&rig.host.memory[at..at + 6], &GUEST_MAC);
}

#[test]
fn the_gateway_answers_an_arp_request_and_the_guest_is_told() {
    let mut rig = rig();
    let frame = arp_request(GATEWAY);
    assert_eq!(transmit(&mut rig, &frame), i64::try_from(frame.len()).unwrap());
    assert_eq!(rig.host.raised, 1);
    let reply = receive(&mut rig);
    assert_eq!(&reply[ETHERNET_BYTES + 6..ETHERNET_BYTES + 8], [0, 2]);
    assert_eq!(&reply[ETHERNET_BYTES + 8..ETHERNET_BYTES + 14], &GATEWAY_MAC);
    assert_eq!(rig.device.rx_len(), 0);
}

#[test]
fn a_frame_longer_than_the_wire_allows_is_refused_with_an_errno() {
    let mut rig = rig();
    assert!(rig.device.send(&mut rig.host, FRAME_AT, i64::from(u32::MAX)) < 0);
    assert!(rig.device.send(&mut rig.host, u64::try_from(MEMORY_BYTES).unwrap(), 64) < 0);
}

#[test]
fn a_name_the_guest_asks_for_goes_to_the_platform_and_its_answer_comes_back_through_the_events() {
    let mut rig = rig();
    transmit(&mut rig, &dns_query("example.org"));
    let (token, name) = rig.world.borrow().lookups[0].clone();
    assert_eq!(name, "example.org");
    assert_eq!(rig.device.rx_len(), 0);
    rig.world
        .borrow_mut()
        .events
        .push(NetEvent::LookupDone(token, LookupResult::Addresses(vec![FAKE_ADDRESS])));
    rig.device.poll_timers(&mut rig.host);
    let reply = receive(&mut rig);
    assert!(reply.windows(4).any(|window| window == FAKE_ADDRESS.to_be_bytes()));
}

#[test]
fn an_event_the_platform_hands_out_after_a_call_is_handled_before_the_call_returns() {
    let mut rig = rig();
    rig.world.borrow_mut().events.push(NetEvent::TcpClosed(99, None));
    transmit(&mut rig, &arp_request(GATEWAY));
    assert_eq!(rig.world.borrow().events.len(), 0);
    assert_eq!(rig.world.borrow().logs.len(), 0);
}

#[test]
fn closing_the_device_destroys_the_sockets_of_the_platform() {
    let mut rig = rig();
    rig.device.close(&mut rig.host);
    assert!(rig.world.borrow().destroyed);
}

#[test]
fn the_timers_the_stack_arms_are_polled_by_the_clock_of_the_platform() {
    let mut rig = rig();
    assert_eq!(rig.device.next_timer_in(), None);
    transmit(&mut rig, &udp_frame(REMOTE, REMOTE_PORT, b"ping"));
    let armed = rig.device.next_timer_in().expect("a datagram flow arms its sweep");
    rig.world.borrow_mut().clock = f64::from(u32::try_from(armed).unwrap());
    rig.device.poll_timers(&mut rig.host);
    assert!(rig.device.next_timer_in().is_some());
}
