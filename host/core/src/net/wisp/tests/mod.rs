use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use device_net_stack::{CloseCause, LookupResult};

use super::protocol::{
    CLOSE_BLOCKED, CLOSE_CONNECTION_REFUSED, CLOSE_VOLUNTARY, PACKET_CLOSE, PACKET_CONNECT, PACKET_CONTINUE,
    PACKET_DATA, STREAM_TCP, STREAM_UDP, decode,
};
use super::{SocketId, WispClient, WispHost};
use crate::net::NetEvent;

const URL: &str = "wss://site.test/wisp/";
const SECOND_URL: &str = "wss://other.test/wisp/";
const CREDIT: u32 = 3;
const CONN: u32 = 7;
const FLOW: u32 = 9;
const START: u64 = 1000;
const FAILED_RETRY: u64 = 5000;
const HANDSHAKE_TIMEOUT: u64 = 10000;

#[derive(Default)]
struct World {
    opened: Vec<(SocketId, String)>,
    refused_urls: Vec<String>,
    sent: Vec<(SocketId, Vec<u8>)>,
    closed: Vec<SocketId>,
    buffered: HashMap<SocketId, usize>,
    logs: Vec<String>,
}

#[derive(Clone, Default)]
struct Host(Rc<RefCell<World>>);

impl WispHost for Host {
    fn open(&mut self, socket: SocketId, url: &str) -> bool {
        let mut world = self.0.borrow_mut();
        if world.refused_urls.iter().any(|refused| refused == url) {
            return false;
        }
        world.opened.push((socket, url.to_owned()));
        true
    }

    fn send(&mut self, socket: SocketId, bytes: &[u8]) {
        self.0.borrow_mut().sent.push((socket, bytes.to_vec()));
    }

    fn close(&mut self, socket: SocketId) {
        self.0.borrow_mut().closed.push(socket);
    }

    fn buffered(&self, socket: SocketId) -> usize {
        self.0.borrow().buffered.get(&socket).copied().unwrap_or_default()
    }

    fn log(&mut self, message: &str) {
        self.0.borrow_mut().logs.push(message.to_owned());
    }
}

fn client(urls: &[&str]) -> (WispClient<Host>, Rc<RefCell<World>>) {
    let host = Host::default();
    let world = Rc::clone(&host.0);
    (WispClient::new(host, urls.iter().map(|url| (*url).to_owned()).collect()), world)
}

fn continue_packet(stream: u32, credit: u32) -> Vec<u8> {
    let mut packet = vec![PACKET_CONTINUE];
    packet.extend(stream.to_le_bytes());
    packet.extend(credit.to_le_bytes());
    packet
}

fn data_packet(stream: u32, body: &[u8]) -> Vec<u8> {
    let mut packet = vec![PACKET_DATA];
    packet.extend(stream.to_le_bytes());
    packet.extend(body);
    packet
}

fn close_packet(stream: u32, reason: Option<u8>) -> Vec<u8> {
    let mut packet = vec![PACKET_CLOSE];
    packet.extend(stream.to_le_bytes());
    packet.extend(reason);
    packet
}

fn connected() -> (WispClient<Host>, Rc<RefCell<World>>) {
    let (mut client, world) = client(&[URL]);
    client.tcp_connect(CONN, "example.org", 443, START);
    client.socket_message(1, &continue_packet(0, CREDIT), START);
    assert_eq!(client.take_events().len(), 1);
    world.borrow_mut().sent.clear();
    (client, world)
}

#[test]
fn a_connection_waits_for_the_server_to_grant_credit_and_then_asks_for_the_name() {
    let (mut client, world) = client(&[URL]);
    client.tcp_connect(CONN, "example.org", 443, START);
    assert_eq!(world.borrow().opened, [(1, URL.to_owned())]);
    assert_eq!(world.borrow().sent.len(), 0);
    assert_eq!(client.take_events().len(), 0);
    client.socket_message(1, &continue_packet(0, CREDIT), START + 40);
    let sent = world.borrow().sent.clone();
    assert_eq!(sent.len(), 1);
    let connect = decode(&sent[0].1).unwrap();
    assert_eq!((connect.kind, connect.stream), (PACKET_CONNECT, 1));
    assert_eq!(&connect.body[..1], [STREAM_TCP]);
    assert_eq!(&connect.body[3..], b"example.org");
    assert!(matches!(client.take_events().as_slice(), [NetEvent::TcpConnected(CONN)]));
    assert_eq!(
        world.borrow().logs,
        ["[net] wisp connected: wss://site.test/wisp/ (handshake 40 ms, buffer 3 packets)"]
    );
}

#[test]
fn with_several_servers_the_first_to_answer_wins_and_the_others_are_closed() {
    let (mut client, world) = client(&[URL, SECOND_URL]);
    client.tcp_connect(CONN, "example.org", 80, START);
    assert_eq!(world.borrow().opened.len(), 2);
    client.socket_message(2, &continue_packet(0, CREDIT), START);
    assert_eq!(world.borrow().closed, [1]);
    assert!(world.borrow().logs[0].contains(SECOND_URL));
    client.take_events();
    client.socket_message(1, &continue_packet(0, 99), START);
    assert_eq!(client.take_events().len(), 0);
}

#[test]
fn written_chunks_leave_as_one_data_packet_and_the_stream_reports_it_drained() {
    let (mut client, world) = connected();
    client.tcp_write(CONN, b"GET ");
    client.tcp_write(CONN, b"/ HTTP/1.1");
    assert_eq!(client.tcp_buffered(CONN), 14);
    assert_eq!(world.borrow().sent.len(), 0);
    let events = client.take_events();
    assert!(matches!(events.as_slice(), [NetEvent::TcpDrained(CONN)]));
    let sent = world.borrow().sent.clone();
    assert_eq!(sent.len(), 1);
    assert_eq!(decode(&sent[0].1).unwrap().body, b"GET / HTTP/1.1");
    assert_eq!(client.tcp_buffered(CONN), 0);
}

#[test]
fn data_waits_for_credit_and_leaves_when_the_server_grants_more() {
    let (mut client, world) = connected();
    for _ in 0..CREDIT {
        client.tcp_write(CONN, b"x");
        client.take_events();
    }
    assert_eq!(world.borrow().sent.len(), CREDIT as usize);
    client.tcp_write(CONN, b"late");
    client.take_events();
    assert_eq!(world.borrow().sent.len(), CREDIT as usize);
    assert_eq!(client.tcp_buffered(CONN), 4);
    client.socket_message(1, &continue_packet(1, 2), START);
    let events = client.take_events();
    assert_eq!(world.borrow().sent.len(), CREDIT as usize + 1);
    assert!(matches!(events.as_slice(), [NetEvent::TcpDrained(CONN)]));
}

#[test]
fn data_from_the_server_reaches_the_connection_and_an_unknown_stream_is_ignored() {
    let (mut client, _world) = connected();
    client.socket_message(1, &data_packet(1, b"hello"), START);
    client.socket_message(1, &data_packet(77, b"stray"), START);
    client.socket_message(1, &[PACKET_DATA], START);
    assert!(matches!(client.take_events().as_slice(), [NetEvent::TcpData(CONN, bytes)] if bytes == b"hello"));
}

#[test]
fn a_voluntary_close_ends_the_connection_cleanly() {
    let (mut client, _world) = connected();
    client.socket_message(1, &close_packet(1, Some(CLOSE_VOLUNTARY)), START);
    assert!(matches!(client.take_events().as_slice(), [NetEvent::TcpClosed(CONN, None)]));
}

#[test]
fn any_other_close_carries_the_reason_as_text() {
    let (mut client, _world) = connected();
    client.socket_message(1, &close_packet(1, Some(CLOSE_BLOCKED)), START);
    let events = client.take_events();
    assert!(
        matches!(events.as_slice(), [NetEvent::TcpClosed(CONN, Some(text))] if text == "wisp: blocked by the proxy")
    );
}

#[test]
fn a_close_without_a_reason_is_unspecified() {
    let (mut client, _world) = connected();
    client.socket_message(1, &close_packet(1, None), START);
    let events = client.take_events();
    assert!(
        matches!(events.as_slice(), [NetEvent::TcpClosed(CONN, Some(text))] if text == "wisp: unspecified")
    );
}

#[test]
fn destroying_an_open_connection_tells_the_server_and_a_closed_one_says_nothing() {
    let (mut client, world) = connected();
    client.tcp_destroy(CONN);
    let sent = world.borrow().sent.clone();
    let close = decode(&sent[0].1).unwrap();
    assert_eq!((close.kind, close.stream, close.body), (PACKET_CLOSE, 1, [CLOSE_VOLUNTARY].as_slice()));
    client.tcp_destroy(CONN);
    assert_eq!(world.borrow().sent.len(), 1);
}

#[test]
fn a_connection_destroyed_before_the_server_answered_is_never_started() {
    let (mut client, world) = client(&[URL]);
    client.tcp_connect(CONN, "example.org", 443, START);
    client.tcp_destroy(CONN);
    client.socket_message(1, &continue_packet(0, CREDIT), START);
    assert_eq!(world.borrow().sent.len(), 0);
    assert_eq!(client.take_events().len(), 0);
}

#[test]
fn a_name_resolves_to_a_fake_address_that_connects_back_to_the_same_name() {
    let (mut client, world) = client(&[URL]);
    client.lookup(5, "example.org");
    let found = client.take_events();
    let [NetEvent::LookupDone(5, LookupResult::Addresses(addresses))] = found.as_slice() else {
        panic!("{found:?}");
    };
    let text = (0..4)
        .rev()
        .map(|shift| ((addresses[0] >> (shift * 8)) & 0xff).to_string())
        .collect::<Vec<_>>()
        .join(".");
    assert_eq!(text, "198.18.0.1");
    client.tcp_connect(CONN, &text, 443, START);
    client.socket_message(1, &continue_packet(0, CREDIT), START);
    let connect = world.borrow().sent[0].1.clone();
    assert_eq!(&decode(&connect).unwrap().body[3..], b"example.org");
}

#[test]
fn an_address_is_resolved_to_itself_and_connected_as_it_is() {
    let (mut client, world) = client(&[URL]);
    client.lookup(5, "93.184.216.34");
    let found = client.take_events();
    assert!(
        matches!(found.as_slice(), [NetEvent::LookupDone(5, LookupResult::Addresses(list))] if list == &[0x5db8_d822])
    );
    client.tcp_connect(CONN, "93.184.216.34", 80, START);
    client.socket_message(1, &continue_packet(0, CREDIT), START);
    assert_eq!(&decode(&world.borrow().sent[0].1).unwrap().body[3..], b"93.184.216.34");
}

#[test]
fn a_server_that_cannot_be_opened_fails_the_connection_and_the_log_says_so_once() {
    let (mut client, world) = client(&[URL]);
    world.borrow_mut().refused_urls.push(URL.to_owned());
    client.tcp_connect(CONN, "example.org", 443, START);
    let events = client.take_events();
    assert!(
        matches!(events.as_slice(), [NetEvent::TcpClosed(CONN, Some(text))] if text == "wisp server unavailable")
    );
    client.tcp_connect(CONN + 1, "example.org", 443, START + 1);
    client.take_events();
    assert_eq!(
        world.borrow().logs,
        ["[net] wisp server wss://site.test/wisp/ unavailable; guest network offline"]
    );
    assert_eq!(world.borrow().opened.len(), 0);
}

#[test]
fn after_a_failure_the_client_waits_before_it_tries_again() {
    let (mut client, world) = client(&[URL]);
    client.tcp_connect(CONN, "example.org", 443, START);
    client.socket_closed(1, START + 10);
    assert_eq!(client.take_events().len(), 1);
    client.tcp_connect(CONN + 1, "example.org", 443, START + FAILED_RETRY - 100);
    assert!(matches!(client.take_events().as_slice(), [NetEvent::TcpClosed(_, Some(_))]));
    assert_eq!(world.borrow().opened.len(), 1);
    client.tcp_connect(CONN + 2, "example.org", 443, START + 10 + FAILED_RETRY);
    assert_eq!(world.borrow().opened.len(), 2);
}

#[test]
fn a_server_that_never_answers_fails_the_connection_after_the_handshake_timeout() {
    let (mut client, world) = client(&[URL, SECOND_URL]);
    client.tcp_connect(CONN, "example.org", 443, START);
    assert_eq!(client.next_deadline_in(START), Some(HANDSHAKE_TIMEOUT));
    client.expire(START + HANDSHAKE_TIMEOUT - 1);
    assert_eq!(client.take_events().len(), 0);
    client.expire(START + HANDSHAKE_TIMEOUT);
    let events = client.take_events();
    assert!(matches!(events.as_slice(), [NetEvent::TcpClosed(CONN, Some(_))]));
    assert_eq!(world.borrow().closed, [1, 2]);
    assert!(world.borrow().logs[0].contains("servers"));
    assert_eq!(client.next_deadline_in(START + HANDSHAKE_TIMEOUT), None);
}

#[test]
fn when_every_server_closes_before_answering_the_handshake_fails() {
    let (mut client, _world) = client(&[URL, SECOND_URL]);
    client.tcp_connect(CONN, "example.org", 443, START);
    client.socket_closed(1, START);
    assert_eq!(client.take_events().len(), 0);
    client.socket_closed(2, START);
    assert!(matches!(client.take_events().as_slice(), [NetEvent::TcpClosed(CONN, Some(_))]));
}

#[test]
fn losing_the_server_closes_every_stream_with_an_error() {
    let (mut client, world) = connected();
    client.udp_open(FLOW, "8.8.8.8", 53, START);
    client.take_events();
    client.socket_closed(1, START);
    let events = client.take_events();
    assert!(matches!(
        events.as_slice(),
        [NetEvent::TcpClosed(CONN, Some(text)), NetEvent::UdpClosed(FLOW, CloseCause::Failed(reason))]
            if text == "wisp connection closed" && reason == "wisp connection closed"
    ));
    assert_eq!(world.borrow().logs.last().unwrap(), "[net] wisp connection closed");
    client.tcp_connect(CONN + 1, "example.org", 443, START);
    assert_eq!(world.borrow().opened.len(), 2);
}

#[test]
fn a_datagram_goes_out_at_once_on_an_open_stream_and_waits_on_a_stream_not_yet_open() {
    let (mut client, world) = client(&[URL]);
    client.udp_open(FLOW, "8.8.8.8", 53, START);
    client.udp_send(FLOW, b"early");
    assert_eq!(world.borrow().sent.len(), 0);
    client.socket_message(1, &continue_packet(0, CREDIT), START);
    client.take_events();
    let sent = world.borrow().sent.clone();
    assert_eq!(sent.len(), 2);
    assert_eq!(&decode(&sent[0].1).unwrap().body[..1], [STREAM_UDP]);
    assert_eq!(decode(&sent[1].1).unwrap().body, b"early");
    client.udp_send(FLOW, b"live");
    assert_eq!(decode(&world.borrow().sent[2].1).unwrap().body, b"live");
}

#[test]
fn a_datagram_is_dropped_while_the_socket_has_a_megabyte_unsent() {
    let (mut client, world) = connected();
    client.udp_open(FLOW, "8.8.8.8", 53, START);
    client.take_events();
    world.borrow_mut().buffered.insert(1, 1 << 20);
    let before = world.borrow().sent.len();
    client.udp_send(FLOW, b"dropped");
    assert_eq!(world.borrow().sent.len(), before);
}

#[test]
fn a_datagram_from_the_server_and_a_refusal_of_the_stream_reach_the_flow() {
    let (mut client, world) = connected();
    client.udp_open(FLOW, "8.8.8.8", 53, START);
    client.take_events();
    client.socket_message(1, &data_packet(2, b"answer"), START);
    client.socket_message(1, &close_packet(2, Some(CLOSE_CONNECTION_REFUSED)), START);
    let events = client.take_events();
    assert!(matches!(&events[0], NetEvent::UdpMessage(FLOW, bytes) if bytes == b"answer"));
    assert!(matches!(&events[1], NetEvent::UdpClosed(FLOW, CloseCause::Refused)));
    assert!(world.borrow().logs.iter().all(|line| !line.contains("UDP")));
}

#[test]
fn a_proxy_that_blocks_udp_is_named_in_the_log_once() {
    let (mut client, world) = connected();
    client.udp_open(FLOW, "8.8.8.8", 53, START);
    client.udp_open(FLOW + 1, "8.8.4.4", 53, START);
    client.take_events();
    client.socket_message(1, &close_packet(2, Some(CLOSE_BLOCKED)), START);
    client.socket_message(1, &close_packet(3, Some(CLOSE_BLOCKED)), START);
    client.take_events();
    let named = world.borrow().logs.iter().filter(|line| line.contains("refused a UDP stream")).count();
    assert_eq!(named, 1);
}
