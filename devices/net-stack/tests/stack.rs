#![allow(clippy::unwrap_used, clippy::panic, clippy::cast_possible_truncation)]

mod support;

use std::rc::Rc;

use device_net_stack::{CloseCause, Config, Egress, LookupResult, Resolver, Stack, TunnelName};
use support::fake::{Call, Fake, TunnelFake};
use support::frames::{
    ACK, DNS, FIN, GATEWAY, GATEWAY_MAC, GUEST, GUEST_MAC, REMOTE, RST, SYN, Segment, arp_request, dns_query,
    icmp_echo, l4_checksum_valid, parse, tcp_fields, tcp_frame, udp_frame,
};
use support::rig::{GUEST_ISN, GUEST_PORT, MSS_AND_SCALE, Rig, WINDOW, nothing, rig, rig_with, tcp_of};

const DHCP_COOKIE: [u8; 4] = [0x63, 0x82, 0x53, 0x63];

#[test]
fn answers_an_arp_request_for_the_gateway_and_learns_the_guest_mac() {
    let mut rig = rig();
    let frames = rig.send(&arp_request(GATEWAY));
    assert_eq!(frames.len(), 1);
    let reply = &frames[0];
    assert_eq!(&reply[0..6], &GUEST_MAC);
    assert_eq!(&reply[6..12], &GATEWAY_MAC);
    assert_eq!(&reply[12..14], &[0x08, 0x06]);
    assert_eq!(&reply[20..22], &[0, 2]);
    assert_eq!(&reply[22..28], &GATEWAY_MAC);
    assert_eq!(&reply[28..32], &GATEWAY.to_be_bytes());
    assert_eq!(&reply[38..42], &GUEST.to_be_bytes());
}

#[test]
fn ignores_arp_for_the_guest_itself_and_for_other_networks() {
    let mut rig = rig();
    nothing(&rig.send(&arp_request(GUEST)));
    nothing(&rig.send(&arp_request(REMOTE)));
}

#[test]
fn echoes_a_ping_to_the_gateway_with_valid_checksums() {
    let mut rig = rig();
    let frames = rig.send(&icmp_echo(GATEWAY, &[9, 8, 7]));
    let reply = parse(&frames[0]);
    assert!(reply.header_valid);
    assert_eq!((reply.source, reply.destination), (GATEWAY, GUEST));
    assert_eq!(reply.l4[0], 0);
    assert_eq!(&reply.l4[4..], &[0, 7, 0, 1, 9, 8, 7]);
    assert_eq!(support::frames::checksum(&reply.l4, 0), 0);
}

#[test]
fn refuses_a_ping_beyond_the_gateway_when_the_backend_cannot_ping() {
    let mut rig = rig();
    let frames = rig.send(&icmp_echo(REMOTE, &[1]));
    let reply = parse(&frames[0]);
    assert_eq!((reply.l4[0], reply.l4[1]), (3, 13));
    assert_eq!(reply.destination, GUEST);
}

#[test]
fn sends_a_ping_to_a_backend_that_can_and_answers_when_it_does() {
    let mut rig = rig_with(Fake { ping: true, ..Fake::default() }, None);
    nothing(&rig.send(&icmp_echo(REMOTE, &[1])));
    let Some(Call::Ping(token, host)) = rig.env.calls.last().cloned() else {
        panic!("no ping was started");
    };
    assert_eq!(host, "93.184.216.34");
    rig.stack.ping_done(&mut rig.env, token, true).unwrap();
    let frames = rig.env.take_frames();
    assert_eq!(parse(&frames[0]).source, REMOTE);
    rig.stack.ping_done(&mut rig.env, token, true).unwrap();
    nothing(&rig.env.take_frames());
}

fn dhcp_request(kind: u8) -> Vec<u8> {
    let mut payload = vec![0; 240];
    payload[0] = 1;
    payload[4..8].copy_from_slice(&[0xde, 0xad, 0xbe, 0xef]);
    payload[28..34].copy_from_slice(&[2, 0, 0, 0, 0, 9]);
    payload[236..240].copy_from_slice(&DHCP_COOKIE);
    payload.extend([53, 1, kind, 255]);
    udp_frame(0xffff_ffff, 68, 67, &payload)
}

fn dhcp_options(reply: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let mut options = Vec::new();
    let mut at = 240;
    while reply[at] != 255 {
        let length = usize::from(reply[at + 1]);
        options.push((reply[at], reply[at + 2..at + 2 + length].to_vec()));
        at += 2 + length;
    }
    options
}

#[test]
fn offers_the_guest_address_with_mask_router_dns_lease_and_mtu() {
    let mut rig = rig_with(Fake::with_udp(), Some(1400));
    let frames = rig.send(&dhcp_request(1));
    let parsed = parse(&frames[0]);
    assert_eq!(&frames[0][0..6], &[255; 6]);
    assert_eq!((parsed.source, parsed.destination), (GATEWAY, 0xffff_ffff));
    let reply = &parsed.l4[8..];
    assert_eq!(&reply[4..8], &[0xde, 0xad, 0xbe, 0xef]);
    assert_eq!(&reply[16..20], &GUEST.to_be_bytes());
    let options = dhcp_options(reply);
    assert_eq!(options[0], (53, vec![2]));
    assert!(options.contains(&(51, 86400_u32.to_be_bytes().to_vec())));
    assert!(options.contains(&(1, vec![255, 255, 255, 0])));
    assert!(options.contains(&(3, GATEWAY.to_be_bytes().to_vec())));
    assert!(options.contains(&(6, DNS.to_be_bytes().to_vec())));
    assert!(options.contains(&(28, vec![10, 0, 2, 255])));
    assert!(options.contains(&(26, vec![0x05, 0x78])));
    assert!(l4_checksum_valid(&parsed));
}

#[test]
fn an_inform_is_acknowledged_without_an_address_or_a_lease() {
    let mut rig = rig();
    let frames = rig.send(&dhcp_request(8));
    let reply = &parse(&frames[0]).l4[8..];
    assert_eq!(&reply[16..20], &[0; 4]);
    let options = dhcp_options(reply);
    assert_eq!(options[0], (53, vec![5]));
    assert!(options.iter().all(|(code, _)| *code != 51));
}

#[test]
fn ignores_dhcp_with_a_wrong_cookie_or_an_unknown_message_type() {
    let mut rig = rig();
    let mut wrong = dhcp_request(1);
    let cookie_at = 14 + 20 + 8 + 236;
    wrong[cookie_at] ^= 1;
    nothing(&rig.send(&wrong));
    nothing(&rig.send(&dhcp_request(7)));
}

fn query_frame(name: &str, kind: u16) -> Vec<u8> {
    udp_frame(DNS, 5300, 53, &dns_query(name, kind))
}

fn lookup_token(rig: &Rig) -> u32 {
    match rig.env.calls.iter().rev().find(|call| matches!(call, Call::Lookup(..))) {
        Some(Call::Lookup(token, _)) => *token,
        _ => panic!("no lookup was started"),
    }
}

#[test]
fn answers_a_lookup_with_one_record_per_address() {
    let mut rig = rig();
    nothing(&rig.send(&query_frame("example.com", 1)));
    assert!(rig.env.calls.contains(&Call::Lookup(1, "example.com".to_owned())));
    let result = LookupResult::Addresses(vec![0x0101_0101, 0x0202_0202]);
    let token = lookup_token(&rig);
    rig.stack.lookup_done(&mut rig.env, token, &result).unwrap();
    let frames = rig.env.take_frames();
    let parsed = parse(&frames[0]);
    assert_eq!((parsed.source, parsed.destination), (DNS, GUEST));
    let message = &parsed.l4[8..];
    assert_eq!(&message[0..2], &[0x12, 0x34]);
    assert_eq!(&message[2..4], &[0x81, 0x80]);
    assert_eq!(&message[6..8], &[0, 2]);
    let answers = &message[message.len() - 32..];
    assert_eq!(&answers[0..4], &[0xc0, 0x0c, 0, 1]);
    assert_eq!(&answers[12..16], &[1, 1, 1, 1]);
    assert_eq!(&answers[28..32], &[2, 2, 2, 2]);
    assert!(l4_checksum_valid(&parsed));
}

#[test]
fn answers_name_error_when_nothing_is_found_and_server_failure_with_a_log() {
    let mut rig = rig();
    rig.send(&query_frame("nothing.example", 1));
    let token = lookup_token(&rig);
    rig.stack.lookup_done(&mut rig.env, token, &LookupResult::NotFound).unwrap();
    assert_eq!(parse(&rig.env.take_frames()[0]).l4[8 + 3] & 15, 3);
    rig.send(&query_frame("broken.example", 1));
    let token = lookup_token(&rig);
    rig.stack.lookup_done(&mut rig.env, token, &LookupResult::ServerFailure("down".to_owned())).unwrap();
    assert_eq!(parse(&rig.env.take_frames()[0]).l4[8 + 3] & 15, 2);
    assert!(rig.env.calls.contains(&Call::Log("[net] dns broken.example: down".to_owned())));
    rig.send(&query_frame("empty.example", 1));
    let token = lookup_token(&rig);
    rig.stack.lookup_done(&mut rig.env, token, &LookupResult::Addresses(Vec::new())).unwrap();
    assert_eq!(parse(&rig.env.take_frames()[0]).l4[8 + 3] & 15, 3);
}

#[test]
fn answers_a_lookup_that_fails_while_starting_at_once_and_other_types_without_a_lookup() {
    let mut rig = rig();
    let stack = Rc::clone(&rig.stack);
    rig.env.after("lookup", move |env| stack.lookup_done(env, 1, &LookupResult::NotFound));
    let frames = rig.send(&query_frame("example.com", 1));
    assert_eq!(parse(&frames[0]).l4[8 + 3] & 15, 3);
    let quiet = rig.send(&query_frame("example.com", 28));
    let message = parse(&quiet[0]).l4;
    assert_eq!(&message[8 + 3..8 + 4], &[0x80]);
    assert_eq!(&message[8 + 6..8 + 8], &[0, 0]);
}

#[test]
fn ignores_compressed_names_responses_and_several_questions() {
    let mut rig = rig();
    let mut compressed = dns_query("a.b", 1);
    compressed[12] = 0xc0;
    let mut response = dns_query("a.b", 1);
    response[2] = 0x80;
    let mut two = dns_query("a.b", 1);
    two[5] = 2;
    for payload in [compressed, response, two, vec![1, 2, 3]] {
        nothing(&rig.send(&udp_frame(DNS, 5300, 53, &payload)));
    }
    nothing(&rig.env.calls);
    assert_eq!(rig.stack.core.stats.dns.get(), 0);
}

#[test]
fn reuses_one_flow_for_a_destination_and_forwards_each_datagram() {
    let mut rig = rig();
    rig.send(&udp_frame(REMOTE, 6000, 9999, &[1, 2]));
    rig.send(&udp_frame(REMOTE, 6000, 9999, &[3]));
    let opens = rig.env.calls_of(|call| matches!(call, Call::UdpOpen(..)));
    assert_eq!(opens, vec![Call::UdpOpen(1, "93.184.216.34".to_owned(), 9999)]);
    let sends = rig.env.calls_of(|call| matches!(call, Call::UdpSend(..)));
    assert_eq!(sends, vec![Call::UdpSend(1, vec![1, 2]), Call::UdpSend(1, vec![3])]);
    assert_eq!(rig.stack.udp.len(), 1);
    rig.stack.udp_message(&mut rig.env, 1, &[7, 7]).unwrap();
    let parsed = parse(&rig.env.take_frames()[0]);
    assert_eq!((parsed.source, parsed.destination), (REMOTE, GUEST));
    assert_eq!(&parsed.l4[0..4], &[0x27, 0x0f, 0x17, 0x70]);
}

#[test]
fn closes_flows_idle_for_a_minute_and_stops_sweeping() {
    let mut rig = rig();
    rig.send(&udp_frame(REMOTE, 6000, 9999, &[1]));
    let Some(Call::ArmRepeating(sweep, 15000)) =
        rig.env.calls.iter().find(|call| matches!(call, Call::ArmRepeating(..))).cloned()
    else {
        panic!("the sweep was not armed");
    };
    rig.env.now = 59_000.0;
    rig.stack.timer_fired(&mut rig.env, sweep).unwrap();
    assert_eq!(rig.stack.udp.len(), 1);
    rig.env.now = 60_001.0;
    rig.stack.timer_fired(&mut rig.env, sweep).unwrap();
    assert_eq!(rig.stack.udp.len(), 0);
    assert_eq!(rig.stack.udp.sweep_timer(), None);
    assert!(rig.env.calls.contains(&Call::UdpClose(1)));
    assert!(rig.env.calls.contains(&Call::Clear(sweep)));
}

#[test]
fn evicts_the_least_recently_used_flow_at_the_limit() {
    let mut rig = rig();
    for port in 0..256_u16 {
        rig.env.now = f64::from(port);
        rig.send(&udp_frame(REMOTE, 7000 + port, 1, &[1]));
    }
    rig.env.now = 300.0;
    rig.send(&udp_frame(REMOTE, 7000, 1, &[2]));
    rig.send(&udp_frame(REMOTE, 8000, 1, &[3]));
    assert_eq!(rig.stack.udp.len(), 256);
    assert!(rig.env.calls.contains(&Call::UdpClose(2)));
    assert!(!rig.env.calls.contains(&Call::UdpClose(1)));
}

#[test]
fn a_flow_closed_while_opening_answers_port_unreachable_and_is_not_kept() {
    let mut rig = rig();
    let stack = Rc::clone(&rig.stack);
    rig.env.after("udp_open", move |env| stack.udp_closed(env, 1, &CloseCause::Refused));
    let frames = rig.send(&udp_frame(REMOTE, 6000, 9999, &[1]));
    let parsed = parse(&frames[0]);
    assert_eq!((parsed.l4[0], parsed.l4[1]), (3, 3));
    assert_eq!((parsed.source, parsed.destination), (REMOTE, GUEST));
    assert_eq!(rig.stack.udp.len(), 0);
    nothing(&rig.env.calls_of(|call| matches!(call, Call::UdpSend(..))));
}

#[test]
fn logs_a_repeated_flow_failure_once() {
    let mut rig = rig();
    for port in 0..2_u16 {
        rig.send(&udp_frame(REMOTE, 6000 + port, 1, &[1]));
        rig.stack
            .udp_closed(&mut rig.env, u32::from(port) + 1, &CloseCause::Failed("broke".to_owned()))
            .unwrap();
    }
    let logs = rig.env.calls_of(|call| matches!(call, Call::Log(..)));
    assert_eq!(logs, vec![Call::Log("[net] udp 93.184.216.34:1: broke".to_owned())]);
}

#[test]
fn a_backend_without_udp_answers_port_unreachable() {
    let mut rig = rig_with(Fake::default(), None);
    let frames = rig.send(&udp_frame(REMOTE, 6000, 9999, &[1]));
    assert_eq!(parse(&frames[0]).l4[1], 3);
    nothing(&rig.env.calls);
}

#[test]
fn connects_to_the_backend_and_answers_with_options_once_it_connects() {
    let mut rig = rig();
    nothing(&rig.syn(&MSS_AND_SCALE));
    assert_eq!(rig.env.calls, vec![Call::Connect(1, "93.184.216.34".to_owned(), 443)]);
    rig.stack.tcp_connected(&mut rig.env, 1).unwrap();
    let frames = rig.env.take_frames();
    let parsed = parse(&frames[0]);
    assert!(parsed.header_valid && l4_checksum_valid(&parsed));
    let (seq, ack, flags, _) = tcp_fields(&parsed);
    assert_eq!(flags, SYN | ACK);
    assert_eq!(ack, GUEST_ISN + 1);
    assert_eq!(&parsed.l4[20..28], &[2, 4, 0x05, 0xb4, 1, 3, 3, 4]);
    assert_eq!(&parsed.l4[14..16], &[0x40, 0x00]);
    assert_eq!(seq, 0x8000_0000);
}

#[test]
fn omits_the_window_scale_option_when_the_guest_did_not_offer_one() {
    let mut rig = rig();
    rig.syn(&[]);
    rig.stack.tcp_connected(&mut rig.env, 1).unwrap();
    let parsed = parse(&rig.env.take_frames()[0]);
    assert_eq!(&parsed.l4[20..], &[2, 4, 0x05, 0xb4]);
}

#[test]
fn forwards_guest_data_once_and_acknowledges_it() {
    let mut rig = rig();
    let mut flow = rig.established(&MSS_AND_SCALE);
    let frames = rig.guest_segment(&mut flow, ACK, &[1, 2, 3], WINDOW);
    assert_eq!(rig.env.calls_of(|call| matches!(call, Call::Write(..))), vec![Call::Write(1, vec![1, 2, 3])]);
    let (_, ack, flags, _) = tcp_fields(&parse(&frames[0]));
    assert_eq!((flags, ack), (ACK, GUEST_ISN + 4));
    let before = flow.sent - 3;
    let duplicate = Segment {
        source_port: GUEST_PORT,
        destination_port: 443,
        seq: before,
        ack: flow.received,
        flags: ACK,
        window: WINDOW,
        options: &[],
        payload: &[1, 2, 3],
    };
    let frames = rig.send(&tcp_frame(REMOTE, &duplicate));
    assert_eq!(rig.env.calls_of(|call| matches!(call, Call::Write(..))).len(), 1);
    assert_eq!(tcp_of(&frames)[0].1, GUEST_ISN + 4);
}

#[test]
fn sends_backend_data_in_segments_no_larger_than_the_mss_or_the_window() {
    let mut rig = rig();
    let mut flow = rig.established(&[2, 4, 0x01, 0x00, 1, 3, 3, 0]);
    rig.guest_segment(&mut flow, ACK, &[], 1000);
    rig.stack.tcp_data(&mut rig.env, 1, &[7; 3000]).unwrap();
    let frames = rig.env.take_frames();
    let sizes: Vec<usize> = tcp_of(&frames).iter().map(|(_, _, _, payload)| payload.len()).collect();
    assert_eq!(sizes, vec![256, 256, 256, 232]);
    assert!(frames.iter().all(|frame| l4_checksum_valid(&parse(frame))));
    let mut received = flow.received;
    for (seq, _, _, payload) in tcp_of(&frames) {
        assert_eq!(seq, received);
        received += u32::try_from(payload.len()).unwrap();
    }
}

#[test]
fn pauses_the_backend_over_the_high_mark_and_resumes_below_half() {
    let mut rig = rig();
    let mut flow = rig.established(&MSS_AND_SCALE);
    rig.guest_segment(&mut flow, ACK, &[], u16::MAX);
    rig.stack.tcp_data(&mut rig.env, 1, &vec![0; 600_000]).unwrap();
    assert_eq!(rig.env.calls_of(|call| matches!(call, Call::Pause(..))), vec![Call::Pause(1)]);
    nothing(&rig.env.calls_of(|call| matches!(call, Call::Resume(..))));
    flow.received += 400_000;
    rig.guest_segment(&mut flow, ACK, &[], u16::MAX);
    assert_eq!(rig.env.calls_of(|call| matches!(call, Call::Resume(..))), vec![Call::Resume(1)]);
}

#[test]
fn retransmits_with_backoff_and_resets_after_eight_unanswered_timeouts() {
    let mut rig = rig();
    rig.established(&MSS_AND_SCALE);
    rig.stack.tcp_data(&mut rig.env, 1, &[5; 100]).unwrap();
    assert_eq!(rig.env.take_frames().len(), 1);
    let armed = |env: &Fake| -> (u32, u32) {
        match env.calls.iter().rev().find(|call| matches!(call, Call::Arm(..))) {
            Some(Call::Arm(timer, delay)) => (*timer, *delay),
            _ => panic!("no timer"),
        }
    };
    let mut delays = Vec::new();
    for _ in 0..8 {
        let (timer, delay) = armed(&rig.env);
        delays.push(delay);
        rig.stack.timer_fired(&mut rig.env, timer).unwrap();
        let again = rig.env.take_frames();
        assert_eq!(tcp_of(&again).len(), 1, "one retransmission per timeout");
        assert_eq!(tcp_of(&again)[0].3.len(), 100);
    }
    assert_eq!(delays, vec![1000, 2000, 4000, 8000, 8000, 8000, 8000, 8000]);
    let (timer, _) = armed(&rig.env);
    rig.stack.timer_fired(&mut rig.env, timer).unwrap();
    let frames = rig.env.take_frames();
    assert_eq!(tcp_of(&frames)[0].2, RST | ACK);
    assert_eq!(rig.stack.tcp.len(), 0);
    assert!(rig.env.calls.contains(&Call::Destroy(1)));
    assert!(
        rig.env
            .calls
            .iter()
            .any(|call| matches!(call, Call::Log(text) if text.ends_with("guest unresponsive, resetting")))
    );
}

#[test]
fn acknowledging_everything_stops_the_retransmission_timer() {
    let mut rig = rig();
    let mut flow = rig.established(&MSS_AND_SCALE);
    rig.stack.tcp_data(&mut rig.env, 1, &[5; 100]).unwrap();
    let frames = rig.env.take_frames();
    flow.received = tcp_of(&frames)[0].0 + 100;
    rig.guest_segment(&mut flow, ACK, &[], WINDOW);
    let timer = match rig.env.calls.iter().rev().find(|call| matches!(call, Call::Arm(..))) {
        Some(Call::Arm(timer, _)) => *timer,
        _ => panic!("no timer"),
    };
    assert!(rig.env.calls.contains(&Call::Clear(timer)));
}

#[test]
fn resets_segments_for_unknown_connections_the_way_tcp_requires() {
    let mut rig = rig();
    let with_ack = Segment {
        source_port: 1,
        destination_port: 2,
        seq: 10,
        ack: 20,
        flags: ACK,
        window: 0,
        options: &[],
        payload: &[],
    };
    let (seq, _, flags, _) = tcp_of(&rig.send(&tcp_frame(REMOTE, &with_ack)))[0].clone();
    assert_eq!((seq, flags), (20, RST));
    let without = Segment {
        source_port: 1,
        destination_port: 2,
        seq: 10,
        ack: 0,
        flags: FIN,
        window: 0,
        options: &[],
        payload: &[1, 2],
    };
    let (seq, ack, flags, _) = tcp_of(&rig.send(&tcp_frame(REMOTE, &without)))[0].clone();
    assert_eq!((seq, ack, flags), (0, 13, RST | ACK));
    let reset = Segment {
        source_port: 1,
        destination_port: 2,
        seq: 10,
        ack: 0,
        flags: RST,
        window: 0,
        options: &[],
        payload: &[],
    };
    nothing(&rig.send(&tcp_frame(REMOTE, &reset)));
}

#[test]
fn refuses_the_connection_when_the_backend_closes_it_before_it_opens() {
    let mut rig = rig();
    rig.syn(&[]);
    rig.stack.tcp_closed(&mut rig.env, 1, Some("refused")).unwrap();
    let frames = rig.env.take_frames();
    let (seq, ack, flags, _) = tcp_fields(&parse(&frames[0]));
    assert_eq!((seq, ack, flags), (0, GUEST_ISN + 1, RST | ACK));
    assert_eq!(rig.stack.tcp.len(), 0);
    assert!(rig.env.calls.contains(&Call::Log("[net] tcp connect 93.184.216.34:443: refused".to_owned())));
}

#[test]
fn finishes_after_both_directions_close_in_either_order() {
    let mut rig = rig();
    let mut flow = rig.established(&MSS_AND_SCALE);
    rig.guest_segment(&mut flow, ACK | FIN, &[], WINDOW);
    assert!(rig.env.calls.contains(&Call::End(1)));
    rig.stack.tcp_remote_end(&mut rig.env, 1).unwrap();
    let frames = rig.env.take_frames();
    let (seq, _, flags, _) = tcp_of(&frames).last().unwrap().clone();
    assert_eq!(flags, ACK | FIN);
    flow.received = seq + 1;
    assert_eq!(rig.stack.tcp.len(), 1);
    rig.guest_segment(&mut flow, ACK, &[], WINDOW);
    assert_eq!(rig.stack.tcp.len(), 0);
    assert!(rig.env.calls.contains(&Call::Destroy(1)));
}

#[test]
fn a_guest_reset_closes_the_connection_and_ignores_later_backend_events() {
    let mut rig = rig();
    let mut flow = rig.established(&MSS_AND_SCALE);
    nothing(&rig.guest_segment(&mut flow, RST, &[], 0));
    assert_eq!(rig.stack.tcp.len(), 0);
    rig.stack.tcp_data(&mut rig.env, 1, &[1]).unwrap();
    rig.stack.tcp_remote_end(&mut rig.env, 1).unwrap();
    rig.stack.tcp_closed(&mut rig.env, 1, None).unwrap();
    nothing(&rig.env.take_frames());
}

#[test]
fn a_guest_mss_of_zero_sends_nothing_instead_of_looping() {
    let mut rig = rig();
    rig.established(&[2, 4, 0, 0]);
    rig.stack.tcp_data(&mut rig.env, 1, &[1; 10]).unwrap();
    nothing(&rig.env.take_frames());
}

#[test]
fn a_truncated_mss_option_drops_the_frame_but_not_before_closing_the_old_connection() {
    let mut rig = rig();
    rig.syn(&[]);
    let segment = Segment {
        source_port: GUEST_PORT,
        destination_port: 443,
        seq: GUEST_ISN + 50,
        ack: 0,
        flags: SYN,
        window: WINDOW,
        options: &[2, 4, 5, 0xb4],
        payload: &[],
    };
    let mut frame = tcp_frame(REMOTE, &segment);
    frame.truncate(frame.len() - 1);
    frame[14 + 2..14 + 4].copy_from_slice(&0_u16.to_be_bytes());
    assert!(rig.stack.send(&mut rig.env, &frame).is_err());
    assert_eq!(rig.stack.tcp.len(), 0);
    assert!(rig.env.calls.contains(&Call::Destroy(1)));
}

#[test]
fn closing_the_stack_destroys_connections_and_flows_in_creation_order() {
    let mut rig = rig();
    rig.syn(&[]);
    rig.send(&udp_frame(REMOTE, 6000, 1, &[1]));
    rig.send(&udp_frame(REMOTE, 6001, 1, &[1]));
    rig.env.calls.clear();
    rig.stack.close(&mut rig.env).unwrap();
    let closes = rig.env.calls_of(|call| matches!(call, Call::Destroy(..) | Call::UdpClose(..)));
    assert_eq!(closes, vec![Call::Destroy(1), Call::UdpClose(1), Call::UdpClose(2)]);
    assert_eq!((rig.stack.tcp.len(), rig.stack.udp.len()), (0, 0));
}

const TUNNEL_ADDRESS: u32 = 0x6440_0007;
const PEER: u32 = 0x6440_0009;
const FIRST_SERVER: u32 = 0x0101_0101;
const SECOND_SERVER: u32 = 0x0808_0808;
const FORWARD_MS: u32 = 2000;

fn tunnel_rig(tunnel: TunnelFake) -> Rig {
    let config = Config { host_loopback: true, mtu: None, has_tunnel: true };
    let env = Fake { tunnel, ..Fake::with_udp() };
    Rig { stack: Rc::new(Stack::new(config, GUEST_MAC)), env }
}

fn routed(extra: TunnelFake) -> TunnelFake {
    TunnelFake { address: TUNNEL_ADDRESS, routed: true, accepts: true, ..extra }
}

fn servers() -> Vec<Resolver> {
    vec![Resolver { address: FIRST_SERVER, port: 53 }, Resolver { address: SECOND_SERVER, port: 53 }]
}

fn last_timer(env: &Fake) -> u32 {
    match env.calls.iter().rev().find(|call| matches!(call, Call::Arm(..))) {
        Some(Call::Arm(timer, _)) => *timer,
        _ => panic!("no timer is armed"),
    }
}

#[test]
fn sends_routed_packets_through_the_tunnel_and_counts_them() {
    let packets = vec![vec![1; 10], vec![2; 20]];
    let tunnel = routed(TunnelFake {
        egress: Some(Egress::Packets { packets, segmented: true, fragmented: false }),
        ..TunnelFake::default()
    });
    let mut rig = tunnel_rig(tunnel);
    nothing(&rig.send(&udp_frame(PEER, 5000, 9, &[1])));
    assert_eq!(rig.env.tunnel.sent, vec![vec![1; 10], vec![2; 20]]);
    assert_eq!(rig.env.tunnel.noted, 1);
    let stats = &rig.stack.core.tunnel_stats;
    let counted = (stats.tx.get(), stats.tx_bytes.get(), stats.segmented.get(), stats.fragmented.get());
    assert_eq!(counted, (2, 30, 1, 0));
}

#[test]
fn answers_host_unreachable_when_the_tunnel_is_down_or_refuses() {
    let mut down = tunnel_rig(TunnelFake { routed: true, ..TunnelFake::default() });
    let frames = down.send(&udp_frame(PEER, 5000, 9, &[1]));
    assert_eq!((parse(&frames[0]).l4[0], parse(&frames[0]).l4[1]), (3, 1));
    assert_eq!(down.stack.core.tunnel_stats.no_route.get(), 1);
    let tunnel = TunnelFake {
        egress: Some(Egress::Packets { packets: vec![vec![1; 10]], segmented: false, fragmented: false }),
        ..routed(TunnelFake::default())
    };
    let mut refusing = tunnel_rig(TunnelFake { accepts: false, ..tunnel });
    refusing.env.tunnel.address = TUNNEL_ADDRESS;
    refusing.env.tunnel.routed = true;
    let frames = refusing.send(&udp_frame(PEER, 5000, 9, &[1]));
    assert_eq!(parse(&frames[0]).l4[1], 1);
}

#[test]
fn answers_fragmentation_needed_with_the_tunnel_mtu() {
    let mut rig =
        tunnel_rig(routed(TunnelFake { egress: Some(Egress::FragmentationNeeded), ..TunnelFake::default() }));
    let frames = rig.send(&udp_frame(PEER, 5000, 9, &[1]));
    let reply = parse(&frames[0]);
    assert_eq!((reply.l4[0], reply.l4[1]), (3, 4));
    assert_eq!(&reply.l4[6..8], &1280_u16.to_be_bytes());
    assert_eq!(rig.stack.core.tunnel_stats.frag_needed.get(), 1);
}

#[test]
fn a_packet_to_the_guests_own_tunnel_address_comes_back_to_the_guest() {
    let packet = ip_packet_for_guest();
    let tunnel = TunnelFake {
        egress: Some(Egress::Packets { packets: vec![packet], segmented: false, fragmented: false }),
        ..routed(TunnelFake::default())
    };
    let mut rig = tunnel_rig(tunnel);
    let frames = rig.send(&udp_frame(TUNNEL_ADDRESS, 5000, 9, &[1]));
    assert_eq!(frames.len(), 1);
    assert_eq!(&frames[0][0..6], &GUEST_MAC);
    assert_eq!(rig.stack.core.tunnel_stats.rx.get(), 1);
    nothing(&rig.env.tunnel.sent);
}

fn ip_packet_for_guest() -> Vec<u8> {
    let datagram =
        [&9_u16.to_be_bytes()[..], &5000_u16.to_be_bytes(), &9_u16.to_be_bytes(), &[0, 0, 7]].concat();
    support::frames::ip_packet(17, PEER, TUNNEL_ADDRESS, &datagram)
}

#[test]
fn drops_tunnel_packets_for_other_addresses_or_from_the_stacks_own_range() {
    let mut rig = tunnel_rig(routed(TunnelFake::default()));
    let from_subnet = support::frames::ip_packet(17, GATEWAY, TUNNEL_ADDRESS, &[0; 12]);
    rig.stack.tunnel_input(&mut rig.env, &from_subnet, false).unwrap();
    rig.stack.tunnel_input(&mut rig.env, &[0x45, 0, 0], false).unwrap();
    assert_eq!(rig.stack.core.tunnel_stats.dropped.get(), 2);
    nothing(&rig.env.frames);
}

#[test]
fn forwards_a_dns_query_through_an_exit_node_and_relays_the_first_matching_reply() {
    let mut rig = tunnel_rig(routed(TunnelFake { exit: Some(servers()), ..TunnelFake::default() }));
    nothing(&rig.send(&udp_frame(DNS, 5300, 53, &dns_query("example.com", 1))));
    assert_eq!(rig.env.tunnel.sent.len(), 1);
    let query = rig.env.tunnel.sent[0].clone();
    assert_eq!(&query[16..20], &FIRST_SERVER.to_be_bytes());
    assert_eq!(rig.stack.dns.forwards(), 1);
    let our_port = [query[20], query[21]];
    let reply = [
        &53_u16.to_be_bytes()[..],
        &our_port,
        &22_u16.to_be_bytes(),
        &[0, 0],
        &[0x12, 0x34, 0x81, 0x80, 0, 1, 0, 0, 0, 0, 0, 0],
    ]
    .concat();
    let packet = support::frames::ip_packet(17, FIRST_SERVER, TUNNEL_ADDRESS, &reply);
    rig.stack.tunnel_input(&mut rig.env, &packet, false).unwrap();
    assert_eq!(rig.stack.dns.forwards(), 0);
    let Some(Call::Defer(token)) =
        rig.env.calls.iter().rev().find(|call| matches!(call, Call::Defer(..))).cloned()
    else {
        panic!("the answer was not resumed");
    };
    rig.stack.deferred(&mut rig.env, token).unwrap();
    let frames = rig.env.take_frames();
    assert_eq!(&parse(&frames[0]).l4[8..], &reply[8..]);
    assert_eq!(rig.stack.core.tunnel_stats.dns_forwarded.get(), 1);
}

#[test]
fn asks_the_next_exit_resolver_after_the_timeout_and_fails_when_all_are_silent() {
    let mut rig = tunnel_rig(routed(TunnelFake { exit: Some(servers()), ..TunnelFake::default() }));
    rig.send(&udp_frame(DNS, 5300, 53, &dns_query("example.com", 1)));
    assert!(rig.env.calls.contains(&Call::Arm(last_timer(&rig.env), FORWARD_MS)));
    let timer = last_timer(&rig.env);
    rig.stack.timer_fired(&mut rig.env, timer).unwrap();
    assert_eq!(&rig.env.tunnel.sent[1][16..20], &SECOND_SERVER.to_be_bytes());
    let timer = last_timer(&rig.env);
    rig.stack.timer_fired(&mut rig.env, timer).unwrap();
    assert_eq!(rig.stack.dns.forwards(), 0);
    let Some(Call::Defer(token)) =
        rig.env.calls.iter().rev().find(|call| matches!(call, Call::Defer(..))).cloned()
    else {
        panic!("the failure was not resumed");
    };
    rig.stack.deferred(&mut rig.env, token).unwrap();
    let frames = rig.env.take_frames();
    assert_eq!(parse(&frames[0]).l4[8 + 3] & 15, 2);
    assert_eq!(rig.stack.core.tunnel_stats.dns_failed.get(), 1);
}

#[test]
fn answers_a_tunnel_name_without_asking_the_backend() {
    let addresses = TunnelName::Addresses(vec![PEER]);
    let mut rig = tunnel_rig(routed(TunnelFake { name: Some(addresses), ..TunnelFake::default() }));
    let frames = rig.send(&udp_frame(DNS, 5300, 53, &dns_query("Peer.TS.net", 1)));
    assert!(rig.env.calls.contains(&Call::Resolve("peer.ts.net".to_owned())));
    assert_eq!(&parse(&frames[0]).l4[8 + 6..8 + 8], &[0, 1]);
    nothing(&rig.env.calls_of(|call| matches!(call, Call::Lookup(..))));
    let missing = tunnel_rig(routed(TunnelFake { name: Some(TunnelName::Empty), ..TunnelFake::default() }))
        .send(&udp_frame(DNS, 5300, 53, &dns_query("gone.ts.net", 1)));
    assert_eq!(parse(&missing[0]).l4[8 + 3] & 15, 3);
}

#[test]
fn a_dhcp_discover_resets_the_tunnel_configuration() {
    let mut rig = tunnel_rig(routed(TunnelFake::default()));
    rig.send(&dhcp_request(1));
    rig.send(&dhcp_request(3));
    assert_eq!(rig.env.calls_of(|call| matches!(call, Call::GuestReset)), vec![Call::GuestReset]);
}
