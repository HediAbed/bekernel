use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::connection::BUFFER_BYTES;
use super::endpoint::Endpoint;
use super::wire::{
    HEADER_BYTES, HOST_CID, Header, OP_CREDIT_UPDATE, OP_REQUEST, OP_RESPONSE, OP_RST, OP_RW, OP_SHUTDOWN,
    SHUTDOWN_RECEIVE, SHUTDOWN_SEND, TYPE_STREAM,
};
use super::{Chunk, ConnectionKey, Peer, VsockError};

const GUEST_PORT: u32 = 1022;
const GUEST_ALLOCATION: u32 = 65536;
const NOW: u64 = 1000;
const CONNECT_PATIENCE: u64 = 5000;
const CHUNK_BYTES: usize = 16384;

#[derive(Default)]
struct Seen {
    chunks: Vec<Chunk>,
    released: usize,
    window_closed: bool,
    answers: Vec<Result<ConnectionKey, VsockError>>,
    abandoned: bool,
}

#[derive(Clone, Default)]
struct Recorder(Rc<RefCell<Seen>>);

impl Peer for Recorder {
    fn chunk(&mut self, chunk: Chunk) {
        self.0.borrow_mut().chunks.push(chunk);
    }

    fn release(&mut self, bytes: usize) {
        self.0.borrow_mut().released += bytes;
    }

    fn close_window(&mut self) {
        self.0.borrow_mut().window_closed = true;
    }

    fn answer(&mut self, outcome: Result<ConnectionKey, VsockError>) -> bool {
        let mut seen = self.0.borrow_mut();
        seen.answers.push(outcome);
        !seen.abandoned
    }
}

fn endpoint() -> Endpoint<Recorder> {
    let mut endpoint = Endpoint::new();
    endpoint.device_ready(3, 32768);
    endpoint
}

fn from_guest(endpoint: &Endpoint<Recorder>, port: u32, op: u16, flags: u32, payload: &[u8]) -> Vec<u8> {
    let header = Header {
        src_cid: endpoint.guest_cid(),
        dst_cid: HOST_CID,
        src_port: GUEST_PORT,
        dst_port: port,
        length: 0,
        kind: TYPE_STREAM,
        op,
        flags,
        buf_alloc: GUEST_ALLOCATION,
        fwd_cnt: 0,
    };
    header.encode(payload)
}

fn header_of(packet: &[u8]) -> Header {
    Header::decode(packet).unwrap()
}

fn connect(endpoint: &mut Endpoint<Recorder>) -> (ConnectionKey, Recorder) {
    let peer = Recorder::default();
    endpoint.connect(GUEST_PORT, CONNECT_PATIENCE, peer.clone(), NOW);
    let request = header_of(&endpoint.take_outbox()[0]);
    assert_eq!((request.op, request.dst_port), (OP_REQUEST, GUEST_PORT));
    endpoint.receive(&from_guest(endpoint, request.src_port, OP_RESPONSE, 0, &[]), NOW);
    let answer = peer.0.borrow().answers[0].clone();
    (answer.unwrap(), peer)
}

fn listening(port: u32) -> (Endpoint<Recorder>, Rc<RefCell<Vec<Recorder>>>) {
    let mut endpoint = endpoint();
    let accepted = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&accepted);
    endpoint.listen(
        port,
        Box::new(move |_key| {
            let peer = Recorder::default();
            sink.borrow_mut().push(peer.clone());
            peer
        }),
    );
    (endpoint, accepted)
}

#[test]
fn a_connect_is_answered_once_the_guest_responds_and_data_flows_both_ways() {
    let mut endpoint = endpoint();
    let (key, peer) = connect(&mut endpoint);
    endpoint.write(key, b"open".to_vec(), NOW);
    let sent = endpoint.take_outbox();
    assert_eq!((header_of(&sent[0]).op, &sent[0][HEADER_BYTES..]), (OP_RW, b"open".as_slice()));
    endpoint.receive(&from_guest(&endpoint, key.local_port, OP_RW, 0, b"reply"), NOW);
    assert_eq!(peer.0.borrow().chunks, [Chunk::Data(b"reply".to_vec())]);
}

#[test]
fn a_write_larger_than_the_guest_credit_is_sent_as_credit_allows() {
    let mut endpoint = endpoint();
    let (key, _peer) = connect(&mut endpoint);
    endpoint.write(key, vec![7; GUEST_ALLOCATION as usize + 100], NOW);
    let sent: usize = endpoint
        .take_outbox()
        .iter()
        .filter(|packet| header_of(packet).op == OP_RW)
        .map(|packet| packet.len() - HEADER_BYTES)
        .sum();
    assert_eq!(sent, GUEST_ALLOCATION as usize);
}

#[test]
fn a_payload_is_cut_to_what_the_device_takes_in_one_packet() {
    let mut endpoint = endpoint();
    let (key, _peer) = connect(&mut endpoint);
    endpoint.write(key, vec![1; 32768], NOW);
    let sizes: Vec<usize> = endpoint
        .take_outbox()
        .iter()
        .filter(|packet| header_of(packet).op == OP_RW)
        .map(|packet| packet.len() - HEADER_BYTES)
        .collect();
    assert_eq!(sizes, [32768 - HEADER_BYTES, HEADER_BYTES]);
}

#[test]
fn the_writer_is_released_for_every_byte_handed_to_the_guest() {
    let mut endpoint = endpoint();
    let (key, peer) = connect(&mut endpoint);
    endpoint.write(key, vec![1; 1000], NOW);
    assert_eq!(peer.0.borrow().released, 1000);
}

#[test]
fn a_reset_from_the_guest_before_the_response_refuses_the_connect() {
    let mut endpoint = endpoint();
    let peer = Recorder::default();
    endpoint.connect(GUEST_PORT, CONNECT_PATIENCE, peer.clone(), NOW);
    let request = header_of(&endpoint.take_outbox()[0]);
    endpoint.receive(&from_guest(&endpoint, request.src_port, OP_RST, 0, &[]), NOW);
    assert_eq!(peer.0.borrow().answers, [Err(VsockError::Refused(GUEST_PORT))]);
    assert_eq!(endpoint.connection_count(), 0);
}

#[test]
fn a_packet_for_a_port_nobody_listens_on_is_answered_with_a_reset() {
    let mut endpoint = endpoint();
    endpoint.receive(&from_guest(&endpoint, 9999, OP_REQUEST, 0, &[]), NOW);
    let answer = header_of(&endpoint.take_outbox()[0]);
    assert_eq!((answer.op, answer.dst_port), (OP_RST, GUEST_PORT));
}

#[test]
fn a_reset_is_never_answered_with_a_reset() {
    let mut endpoint = endpoint();
    endpoint.receive(&from_guest(&endpoint, 9999, OP_RST, 0, &[]), NOW);
    assert_eq!(endpoint.take_outbox().len(), 0);
}

#[test]
fn a_packet_for_another_cid_or_with_a_wrong_length_is_ignored() {
    let mut endpoint = endpoint();
    let mut elsewhere = from_guest(&endpoint, 9999, OP_REQUEST, 0, &[]);
    elsewhere[8] = 9;
    endpoint.receive(&elsewhere, NOW);
    let mut cut = from_guest(&endpoint, 9999, OP_RW, 0, b"abc");
    cut.pop();
    endpoint.receive(&cut, NOW);
    assert_eq!(endpoint.take_outbox().len(), 0);
}

#[test]
fn a_guest_shutdown_of_both_directions_ends_the_stream_in_order_and_resets_the_connection() {
    let mut endpoint = endpoint();
    let (key, peer) = connect(&mut endpoint);
    endpoint.receive(&from_guest(&endpoint, key.local_port, OP_RW, 0, b"x"), NOW);
    endpoint.receive(
        &from_guest(&endpoint, key.local_port, OP_SHUTDOWN, SHUTDOWN_SEND | SHUTDOWN_RECEIVE, &[]),
        NOW,
    );
    assert_eq!(peer.0.borrow().chunks, [Chunk::Data(b"x".to_vec()), Chunk::Eof, Chunk::Eof]);
    assert_eq!(header_of(endpoint.take_outbox().last().unwrap()).op, OP_RST);
    assert_eq!(endpoint.connection_count(), 0);
}

#[test]
fn a_listener_receives_a_guest_connection_and_the_endpoint_answers_it() {
    let (mut endpoint, accepted) = listening(564);
    endpoint.receive(&from_guest(&endpoint, 564, OP_REQUEST, 0, &[]), NOW);
    assert_eq!(accepted.borrow().len(), 1);
    let answer = header_of(&endpoint.take_outbox()[0]);
    assert_eq!((answer.op, answer.buf_alloc), (OP_RESPONSE, BUFFER_BYTES));
}

#[test]
fn a_second_request_on_a_live_connection_resets_it() {
    let (mut endpoint, accepted) = listening(564);
    endpoint.receive(&from_guest(&endpoint, 564, OP_REQUEST, 0, &[]), NOW);
    endpoint.take_outbox();
    endpoint.receive(&from_guest(&endpoint, 564, OP_REQUEST, 0, &[]), NOW);
    assert_eq!(header_of(&endpoint.take_outbox()[0]).op, OP_RST);
    assert_eq!(accepted.borrow()[0].0.borrow().chunks, [Chunk::Reset]);
    assert!(accepted.borrow()[0].0.borrow().window_closed);
}

#[test]
fn a_shutdown_of_the_endpoint_resets_every_open_stream_and_refuses_new_work() {
    let mut endpoint = endpoint();
    let (key, peer) = connect(&mut endpoint);
    endpoint.shutdown();
    assert_eq!(peer.0.borrow().chunks, [Chunk::Reset]);
    endpoint.write(key, b"late".to_vec(), NOW);
    endpoint.receive(&from_guest(&endpoint, 9999, OP_REQUEST, 0, &[]), NOW);
    assert_eq!(endpoint.take_outbox().len(), 0);
}

#[test]
fn a_connect_waits_for_the_timeout_the_caller_asked_for() {
    let mut endpoint = endpoint();
    let peer = Recorder::default();
    endpoint.connect(GUEST_PORT, CONNECT_PATIENCE * 6, peer.clone(), NOW);
    endpoint.take_outbox();
    assert_eq!(endpoint.next_deadline(), Some(NOW + CONNECT_PATIENCE * 6));
    endpoint.tick(NOW + CONNECT_PATIENCE * 2);
    assert_eq!(peer.0.borrow().answers.len(), 0);
    assert_eq!(endpoint.connection_count(), 1);
    endpoint.tick(NOW + CONNECT_PATIENCE * 6);
    assert_eq!(peer.0.borrow().answers, [Err(VsockError::TimedOut)]);
    assert_eq!(endpoint.connection_count(), 0);
    assert_eq!(header_of(&endpoint.take_outbox()[0]).op, OP_RST);
}

#[test]
fn a_response_after_the_caller_gave_up_resets_the_connection() {
    let mut endpoint = endpoint();
    let peer = Recorder::default();
    endpoint.connect(GUEST_PORT, CONNECT_PATIENCE, peer.clone(), NOW);
    let request = header_of(&endpoint.take_outbox()[0]);
    peer.0.borrow_mut().abandoned = true;
    endpoint.receive(&from_guest(&endpoint, request.src_port, OP_RESPONSE, 0, &[]), NOW);
    assert_eq!(endpoint.connection_count(), 0);
    assert_eq!(header_of(&endpoint.take_outbox()[0]).op, OP_RST);
}

#[test]
fn a_guest_that_sends_more_than_the_advertised_buffer_is_reset() {
    let mut endpoint = endpoint();
    let (key, _peer) = connect(&mut endpoint);
    let sends = BUFFER_BYTES as usize / CHUNK_BYTES + 1;
    for _ in 0..sends {
        endpoint.receive(&from_guest(&endpoint, key.local_port, OP_RW, 0, &vec![1; CHUNK_BYTES]), NOW);
    }
    assert_eq!(endpoint.connection_count(), 0);
    assert_eq!(header_of(endpoint.take_outbox().last().unwrap()).op, OP_RST);
}

#[test]
fn credit_returns_to_the_guest_only_as_the_reader_consumes_data() {
    let mut endpoint = endpoint();
    let (key, _peer) = connect(&mut endpoint);
    let half = BUFFER_BYTES as usize / 2;
    for _ in 0..half / CHUNK_BYTES {
        endpoint.receive(&from_guest(&endpoint, key.local_port, OP_RW, 0, &vec![1; CHUNK_BYTES]), NOW);
    }
    let updates = |outbox: Vec<Vec<u8>>| {
        outbox.iter().filter(|packet| header_of(packet).op == OP_CREDIT_UPDATE).count()
    };
    assert_eq!(updates(endpoint.take_outbox()), 0);
    endpoint.consumed(key, half);
    assert_eq!(updates(endpoint.take_outbox()), 1);
}

#[test]
fn a_write_that_finds_no_credit_asks_for_it_again_after_the_retry_time() {
    let mut endpoint = endpoint();
    let (key, _peer) = connect(&mut endpoint);
    endpoint.write(key, vec![1; GUEST_ALLOCATION as usize + 10], NOW);
    let first = endpoint.take_outbox();
    assert_eq!(header_of(first.last().unwrap()).op, super::wire::OP_CREDIT_REQUEST);
    assert!(endpoint.next_deadline().is_some());
    endpoint.tick(NOW + 100);
    assert_eq!(endpoint.take_outbox().len(), 0);
    endpoint.tick(endpoint.next_deadline().unwrap());
    assert_eq!(header_of(endpoint.take_outbox().last().unwrap()).op, super::wire::OP_CREDIT_REQUEST);
}

#[test]
fn closing_a_stream_ends_it_with_a_shutdown_of_both_directions_that_the_guest_must_answer_in_time() {
    let mut endpoint = endpoint();
    let (key, peer) = connect(&mut endpoint);
    endpoint.close(key, NOW);
    let shutdown = header_of(endpoint.take_outbox().last().unwrap());
    assert_eq!((shutdown.op, shutdown.flags), (OP_SHUTDOWN, SHUTDOWN_SEND | SHUTDOWN_RECEIVE));
    assert_eq!(endpoint.connection_count(), 1);
    endpoint.tick(endpoint.next_deadline().unwrap());
    assert_eq!(endpoint.connection_count(), 0);
    assert_eq!(peer.0.borrow().chunks, [Chunk::Reset]);
}

#[test]
fn a_connection_taken_while_a_port_is_in_use_gets_the_next_free_local_port() {
    let mut endpoint = endpoint();
    let first = Cell::new(0);
    for _ in 0..2 {
        let peer = Recorder::default();
        endpoint.connect(GUEST_PORT, CONNECT_PATIENCE, peer, NOW);
        let request = header_of(&endpoint.take_outbox()[0]);
        assert_ne!(request.src_port, first.get());
        first.set(request.src_port);
    }
}
