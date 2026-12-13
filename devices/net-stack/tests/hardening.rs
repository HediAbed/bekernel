#![allow(clippy::unwrap_used, clippy::panic, clippy::cast_possible_truncation)]

mod support;

use std::rc::Rc;

use device_net_stack::{Egress, LookupResult, Stop};
use support::fake::{Call, Fake, TunnelFake};
use support::frames::{
    ACK, DNS, FIN, REMOTE, RST, SYN, Segment, dns_query, l4_checksum_valid, parse, tcp_fields, tcp_frame,
    udp_frame,
};
use support::rig::{GUEST_ISN, GUEST_PORT, MSS_AND_SCALE, Rig, WINDOW, nothing, rig, rig_with, tcp_of};

const REMOTE_PORT: u16 = 443;
const OVERSIZED_CHUNK: usize = 1024 * 1024 + 1;
const CONNECTION_LIMIT: u16 = 1024;
const FIRST_PORT: u16 = 2000;
const LOOKUP_LIMIT: usize = 256;
const ANSWER_LIMIT: usize = 256;
const HUGE_MSS_OPTION: [u8; 8] = [2, 4, 0xff, 0xff, 1, 3, 3, 7];
const TUNNEL_ADDRESS: u32 = 0x6440_0007;
const PEER: u32 = 0x6440_0009;

fn tunnel_rig(tunnel: TunnelFake) -> Rig {
    let config = device_net_stack::Config { host_loopback: true, mtu: None, has_tunnel: true };
    let env = Fake { tunnel, ..Fake::with_udp() };
    Rig { stack: Rc::new(device_net_stack::Stack::new(config, support::frames::GUEST_MAC)), env }
}

fn routed() -> TunnelFake {
    TunnelFake { address: TUNNEL_ADDRESS, routed: true, accepts: true, ..TunnelFake::default() }
}

fn syn_to(rig: &mut Rig, port: u16) -> Result<(), Stop> {
    let segment = Segment {
        source_port: port,
        destination_port: REMOTE_PORT,
        seq: GUEST_ISN,
        ack: 0,
        flags: SYN,
        window: WINDOW,
        options: &[],
        payload: &[],
    };
    rig.stack.send(&mut rig.env, &tcp_frame(REMOTE, &segment))
}

#[test]
fn a_backend_that_closes_inside_end_gets_its_fin_out_before_the_final_ack() {
    let mut rig = rig();
    let mut flow = rig.established(&MSS_AND_SCALE);
    let stack = Rc::clone(&rig.stack);
    rig.env.after("tcp_end", move |env| stack.tcp_closed(env, 1, None));
    let frames = rig.guest_segment(&mut flow, ACK | FIN, &[], WINDOW);
    let flags: Vec<u8> = tcp_of(&frames).iter().map(|(_, _, flags, _)| *flags).collect();
    assert_eq!(flags, vec![ACK | FIN, ACK]);
    let (fin_seq, _, _, _) = tcp_fields(&parse(&frames[0]));
    let (ack_seq, _, _, _) = tcp_fields(&parse(&frames[1]));
    assert_eq!(ack_seq, fin_seq + 1);
}

#[test]
fn a_backend_that_connects_inside_connect_gets_its_syn_ack_out_during_the_syn() {
    let mut rig = rig();
    let stack = Rc::clone(&rig.stack);
    rig.env.after("tcp_connect", move |env| stack.tcp_connected(env, 1));
    let frames = rig.syn(&MSS_AND_SCALE);
    assert_eq!(frames.len(), 1);
    assert_eq!(tcp_fields(&parse(&frames[0])).2, SYN | ACK);
}

#[test]
fn counts_are_readable_from_inside_a_backend_callback() {
    let mut rig = rig();
    let stack = Rc::clone(&rig.stack);
    let seen = Rc::new(std::cell::Cell::new((usize::MAX, usize::MAX)));
    let sink = Rc::clone(&seen);
    rig.env.after("tcp_connect", move |_| {
        sink.set((stack.tcp.len(), stack.pings_in_flight()));
        Ok(())
    });
    rig.syn(&[]);
    assert_eq!(seen.get(), (1, 0));
}

#[test]
fn a_failed_write_import_neither_acknowledges_nor_consumes_the_guest_data() {
    let mut rig = rig();
    let mut flow = rig.established(&MSS_AND_SCALE);
    rig.env.fail_on("tcp_write");
    let before = flow.sent;
    let segment = Segment {
        source_port: GUEST_PORT,
        destination_port: REMOTE_PORT,
        seq: before,
        ack: flow.received,
        flags: ACK,
        window: WINDOW,
        options: &[],
        payload: &[1, 2, 3],
    };
    let outcome = rig.stack.send(&mut rig.env, &tcp_frame(REMOTE, &segment));
    assert_eq!(outcome, Err(Stop::ImportFailed));
    nothing(&rig.env.take_frames());
    rig.env.failing.clear();
    let frames = rig.guest_segment(&mut flow, ACK, &[1, 2, 3], WINDOW);
    assert_eq!(tcp_fields(&parse(&frames[0])).1, before + 3);
}

#[test]
fn a_failed_tunnel_route_check_drops_the_frame_instead_of_using_the_backend() {
    let mut rig = tunnel_rig(routed());
    rig.env.fail_on("tunnel_routes");
    let outcome = rig.stack.send(&mut rig.env, &udp_frame(PEER, 5000, 9, &[1]));
    assert_eq!(outcome, Err(Stop::ImportFailed));
    nothing(&rig.env.calls_of(|call| matches!(call, Call::UdpOpen(..))));
    nothing(&rig.env.take_frames());
    assert_eq!(syn_to_peer(&mut rig), Err(Stop::ImportFailed));
    nothing(&rig.env.calls_of(|call| matches!(call, Call::Connect(..))));
}

fn syn_to_peer(rig: &mut Rig) -> Result<(), Stop> {
    let segment = Segment {
        source_port: GUEST_PORT,
        destination_port: REMOTE_PORT,
        seq: GUEST_ISN,
        ack: 0,
        flags: SYN,
        window: WINDOW,
        options: &[],
        payload: &[],
    };
    rig.stack.send(&mut rig.env, &tcp_frame(PEER, &segment))
}

#[test]
fn a_failed_tunnel_name_or_exit_lookup_answers_nothing_and_never_asks_the_backend() {
    for import in ["tunnel_resolve", "tunnel_exit_dns"] {
        let mut rig = tunnel_rig(routed());
        rig.env.fail_on(import);
        let outcome = rig.stack.send(&mut rig.env, &udp_frame(DNS, 5300, 53, &dns_query("peer.ts.net", 1)));
        assert_eq!(outcome, Err(Stop::ImportFailed), "{import}");
        nothing(&rig.env.calls_of(|call| matches!(call, Call::Lookup(..))));
        nothing(&rig.env.take_frames());
    }
}

#[test]
fn a_failed_mtu_read_sends_no_fragmentation_needed_reply() {
    let mut rig = tunnel_rig(TunnelFake { egress: Some(Egress::FragmentationNeeded), ..routed() });
    rig.env.fail_on("tunnel_mtu");
    let outcome = rig.stack.send(&mut rig.env, &udp_frame(PEER, 5000, 9, &[1]));
    assert_eq!(outcome, Err(Stop::ImportFailed));
    nothing(&rig.env.take_frames());
    assert_eq!(rig.stack.core.tunnel_stats.frag_needed.get(), 0);
}

#[test]
fn a_failed_timer_arm_leaves_no_timer_registered_for_the_connection() {
    let mut rig = rig();
    rig.syn(&[]);
    rig.env.fail_on("timer_arm");
    let outcome = rig.stack.tcp_connected(&mut rig.env, 1);
    assert_eq!(outcome, Err(Stop::ImportFailed));
    assert_eq!(rig.stack.core.owner_of(1), None);
}

#[test]
fn a_backend_queue_beyond_its_limit_resets_the_connection_instead_of_growing() {
    let mut rig = rig();
    let mut flow = rig.established(&MSS_AND_SCALE);
    rig.guest_segment(&mut flow, ACK, &[], 0);
    rig.env.calls.clear();
    rig.stack.tcp_data(&mut rig.env, 1, &vec![0; OVERSIZED_CHUNK]).unwrap();
    let frames = rig.env.take_frames();
    assert_eq!(tcp_of(&frames).last().map(|(_, _, flags, _)| *flags), Some(RST | ACK));
    assert_eq!(rig.stack.tcp.len(), 0);
    assert!(rig.env.calls.contains(&Call::Destroy(1)));
    assert_eq!(rig.env.calls_of(|call| matches!(call, Call::Log(..))).len(), 1);
}

#[test]
fn chunks_that_add_up_past_the_limit_reset_the_connection_too() {
    let mut rig = rig();
    let mut flow = rig.established(&MSS_AND_SCALE);
    rig.guest_segment(&mut flow, ACK, &[], 0);
    for _ in 0..2 {
        rig.stack.tcp_data(&mut rig.env, 1, &vec![0; OVERSIZED_CHUNK / 2]).unwrap();
    }
    assert_eq!(rig.stack.tcp.len(), 1);
    rig.stack.tcp_data(&mut rig.env, 1, &[0; 2]).unwrap();
    assert_eq!(rig.stack.tcp.len(), 0);
}

#[test]
fn an_explicit_overflow_event_resets_without_the_data() {
    let mut rig = rig();
    rig.established(&MSS_AND_SCALE);
    rig.env.take_frames();
    rig.stack.tcp_overflow(&mut rig.env, 1).unwrap();
    let frames = rig.env.take_frames();
    assert_eq!(tcp_fields(&parse(&frames[0])).2, RST | ACK);
    assert_eq!(rig.stack.tcp.len(), 0);
}

#[test]
fn refuses_new_connections_beyond_the_limit_without_calling_the_backend() {
    let mut rig = rig();
    for port in 0..CONNECTION_LIMIT {
        syn_to(&mut rig, FIRST_PORT + port).unwrap();
    }
    assert_eq!(rig.stack.tcp.len(), usize::from(CONNECTION_LIMIT));
    rig.env.take_frames();
    rig.env.calls.clear();
    syn_to(&mut rig, FIRST_PORT + CONNECTION_LIMIT).unwrap();
    let frames = rig.env.take_frames();
    assert_eq!(tcp_fields(&parse(&frames[0])).2, RST | ACK);
    nothing(&rig.env.calls_of(|call| matches!(call, Call::Connect(..))));
    assert_eq!(rig.stack.tcp.len(), usize::from(CONNECTION_LIMIT));
    reset_from(&mut rig, FIRST_PORT);
    syn_to(&mut rig, FIRST_PORT + CONNECTION_LIMIT).unwrap();
    assert!(rig.env.calls.iter().any(|call| matches!(call, Call::Connect(..))));
}

fn reset_from(rig: &mut Rig, port: u16) {
    let segment = Segment {
        source_port: port,
        destination_port: REMOTE_PORT,
        seq: GUEST_ISN + 1,
        ack: 0,
        flags: RST,
        window: 0,
        options: &[],
        payload: &[],
    };
    rig.stack.send(&mut rig.env, &tcp_frame(REMOTE, &segment)).unwrap();
}

#[test]
fn answers_servfail_beyond_the_pending_lookup_limit_without_calling_the_backend() {
    let mut rig = rig();
    for index in 0..LOOKUP_LIMIT {
        let name = format!("host{index}.example");
        rig.send(&udp_frame(DNS, 5300, 53, &dns_query(&name, 1)));
    }
    assert_eq!(rig.env.calls_of(|call| matches!(call, Call::Lookup(..))).len(), LOOKUP_LIMIT);
    let frames = rig.send(&udp_frame(DNS, 5300, 53, &dns_query("one-too-many.example", 1)));
    assert_eq!(parse(&frames[0]).l4[8 + 3] & 15, 2);
    assert_eq!(rig.env.calls_of(|call| matches!(call, Call::Lookup(..))).len(), LOOKUP_LIMIT);
    rig.stack.lookup_done(&mut rig.env, 1, &LookupResult::NotFound).unwrap();
    rig.env.take_frames();
    rig.send(&udp_frame(DNS, 5300, 53, &dns_query("room-again.example", 1)));
    assert_eq!(rig.env.calls_of(|call| matches!(call, Call::Lookup(..))).len(), LOOKUP_LIMIT + 1);
}

#[test]
fn answers_hold_no_more_records_than_the_limit() {
    let mut rig = rig();
    rig.send(&udp_frame(DNS, 5300, 53, &dns_query("many.example", 1)));
    let addresses: Vec<u32> =
        (0..u32::try_from(ANSWER_LIMIT * 2).unwrap()).map(|index| 0x0a00_0000 + index).collect();
    rig.stack.lookup_done(&mut rig.env, 1, &LookupResult::Addresses(addresses)).unwrap();
    let parsed = parse(&rig.env.take_frames()[0]);
    assert_eq!(usize::from(u16::from_be_bytes([parsed.l4[8 + 6], parsed.l4[8 + 7]])), ANSWER_LIMIT);
    assert!(l4_checksum_valid(&parsed));
}

#[test]
fn a_guest_mss_beyond_the_ipv4_length_is_clamped_so_every_frame_is_well_formed() {
    let mut rig = rig_with(Fake::with_udp(), None);
    rig.syn(&HUGE_MSS_OPTION);
    rig.stack.tcp_connected(&mut rig.env, 1).unwrap();
    let (seq, _, _, _) = tcp_fields(&parse(&rig.env.take_frames()[0]));
    let mut flow = support::rig::Flow { sent: GUEST_ISN + 1, received: seq + 1 };
    rig.guest_segment(&mut flow, ACK, &[], u16::MAX);
    rig.stack.tcp_data(&mut rig.env, 1, &vec![9; 200_000]).unwrap();
    let frames = rig.env.take_frames();
    assert!(frames.len() >= 3);
    for frame in &frames {
        let declared = usize::from(u16::from_be_bytes([frame[16], frame[17]]));
        assert_eq!(declared, frame.len() - 14);
        assert!(l4_checksum_valid(&parse(frame)));
    }
    let biggest = tcp_of(&frames).iter().map(|(_, _, _, payload)| payload.len()).max().unwrap();
    assert!(biggest > 60_000 && biggest <= 65_495);
}

#[test]
fn a_flow_that_gets_a_datagram_and_a_close_while_opening_is_answered_in_order() {
    let mut rig = rig();
    let stack = Rc::clone(&rig.stack);
    rig.env.after("udp_open", move |env| {
        stack.udp_message(env, 1, &[5])?;
        stack.udp_closed(env, 1, &device_net_stack::CloseCause::Refused)
    });
    let frames = rig.send(&udp_frame(REMOTE, 6000, 9, &[1]));
    let kinds: Vec<u8> = frames.iter().map(|frame| parse(frame).protocol).collect();
    assert_eq!(kinds, vec![17, 1]);
    assert_eq!(rig.stack.udp.len(), 0);
    assert_eq!(rig.stack.udp.sweep_timer(), None);
    nothing(&rig.env.calls_of(|call| matches!(call, Call::UdpSend(..) | Call::UdpClose(..))));
}

#[test]
fn a_datagram_that_no_ipv4_frame_can_carry_is_dropped_and_the_flow_stays_open() {
    let mut rig = rig();
    rig.send(&udp_frame(REMOTE, 6000, 9999, &[1]));
    rig.stack.udp_message(&mut rig.env, 1, &vec![0; 65_508]).unwrap();
    nothing(&rig.env.take_frames());
    rig.stack.udp_message(&mut rig.env, 1, &vec![0; 65_507]).unwrap();
    let frames = rig.env.take_frames();
    assert_eq!(frames.len(), 1);
    assert_eq!(usize::from(u16::from_be_bytes([frames[0][16], frames[0][17]])), frames[0].len() - 14);
    assert_eq!(rig.stack.udp.len(), 1);
}
