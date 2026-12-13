use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    time::{Duration, Instant},
};

use bekernel_server::{
    Policy, ServeOptions,
    wisp::{
        frame::{CloseReason, Frame, Packet, StreamId, StreamKind},
        limits::Limits,
    },
};
use bytes::Bytes;
use egress_policy::{InterfaceTable, Interfaces, Prefix};
use futures_util::StreamExt;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::oneshot,
    time::{sleep, timeout},
};
use tokio_tungstenite::tungstenite::Message;

use crate::{
    support::{LOOPBACK, PAGE_HTML, TIMEOUT, TestResult, TestServer},
    wisp_client::{
        Client, INITIAL_CREDIT, WISP_PATH, assert_peer_dropped, echo_listener, next_accepted,
        observed_listener, upgrade_status,
    },
};

const QUIET_PERIOD: Duration = Duration::from_millis(300);
const SHORT_TIMEOUT: Duration = Duration::from_millis(300);
const ACTIVITY_INTERVAL: Duration = Duration::from_millis(100);
const ACTIVITY_ROUNDS: usize = 8;
const SMALL_RECEIVE_BUFFER_BYTES: u32 = 4096;
const FULL_PACKET_BYTES: usize = 64 * 1024;
const MESSAGE_HEADER_BYTES: usize = 5;
const HTTP_PORT: u16 = 80;
const TEST_PORT: u16 = 7;
const FLOOD_BLOCK_BYTES: usize = 64 * 1024;
const BUDGET_BYTES: usize = 200_000;
const BUDGET_MAX_PACKETS: usize = 4096;
const POLICY_CLOSE_CODE: u16 = 1008;
const SERVICE_UNAVAILABLE: u16 = 503;
const UPLOAD_STREAM: StreamId = 1;
const UPLOAD_BYTE: u8 = 0xA5;
const RETRY_INTERVAL: Duration = Duration::from_millis(50);
const OVERLONG_HOST_BYTES: usize = 254;

fn origin(server: &TestServer) -> String {
    format!("http://{}", server.address)
}

fn host_network() -> Policy {
    let table = InterfaceTable::new(vec![
        Prefix::new(IpAddr::V4(Ipv4Addr::new(8, 8, 4, 17)), 24),
        Prefix::new(IpAddr::V6(Ipv6Addr::new(0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 5)), 64),
    ]);
    Policy::strict().with_interfaces(Interfaces::fixed(table))
}

#[tokio::test]
async fn host_network_destinations_are_blocked_over_the_wire() -> TestResult {
    let server = TestServer::start(host_network()).await?;
    let mut client = Client::open(&server).await?;
    let blocked = ["8.8.4.4", "8.8.4.200", "2606:4700:4700::1111", "::ffff:8.8.4.4", "64:ff9b::808:404"];
    for (index, host) in blocked.iter().enumerate() {
        let id = StreamId::try_from(index + 1)?;
        client.connect_stream(id, StreamKind::Tcp, host, HTTP_PORT).await?;
        client.expect_close(id, CloseReason::Blocked).await?;
    }
    Ok(())
}

#[tokio::test]
async fn reserved_and_embedded_destinations_are_blocked_over_the_wire() -> TestResult {
    let server = TestServer::start(Policy::strict()).await?;
    let mut client = Client::open(&server).await?;
    let blocked = [
        "198.18.0.1",
        "198.51.100.7",
        "203.0.113.9",
        "192.0.2.1",
        "192.0.0.8",
        "2002:a00:1::1",
        "2001:0:808:808:0:0:f5ff:fffe",
        "64:ff9b:1:a00:0:100:0:0",
        "2001:db8::1",
        "fec0::1",
    ];
    for (index, host) in blocked.iter().enumerate() {
        let id = StreamId::try_from(index + 1)?;
        client.connect_stream(id, StreamKind::Udp, host, HTTP_PORT).await?;
        client.expect_close(id, CloseReason::Blocked).await?;
    }
    Ok(())
}

#[tokio::test]
async fn malformed_hosts_are_refused_at_the_boundary() -> TestResult {
    let server = TestServer::start(Policy::loopback_allowed()).await?;
    let mut client = Client::open(&server).await?;
    let overlong = "a".repeat(OVERLONG_HOST_BYTES);
    let hosts = [
        "bad host",
        "exa\0mple.com",
        "-lead.example",
        "trail-.example",
        "a..b",
        "example.com.",
        "[::1]",
        "127.1",
    ];
    for (index, host) in hosts.iter().copied().chain(std::iter::once(overlong.as_str())).enumerate() {
        let id = StreamId::try_from(index + 1)?;
        client.connect_stream(id, StreamKind::Tcp, host, TEST_PORT).await?;
        client.expect_close(id, CloseReason::InvalidInfo).await?;
    }
    Ok(())
}

#[tokio::test]
async fn full_size_packets_are_carried_and_larger_messages_end_the_session() -> TestResult {
    let server = TestServer::start(Policy::loopback_allowed()).await?;
    let (echo, _task) = echo_listener().await?;
    let mut client = Client::open(&server).await?;
    client.connect_stream(1, StreamKind::Tcp, LOOPBACK, echo.port()).await?;
    let payload = vec![UPLOAD_BYTE; FULL_PACKET_BYTES];
    client.send_data(1, &payload).await?;
    let mut echoed = 0;
    while echoed < payload.len() {
        let frame = client.next_frame().await?;
        if let Packet::Data(chunk) = frame.packet {
            echoed += chunk.len();
        }
    }
    let oversized = vec![UPLOAD_BYTE; FULL_PACKET_BYTES + MESSAGE_HEADER_BYTES + 1];
    client.send_raw(Bytes::from(oversized)).await?;
    let ended = timeout(TIMEOUT, async {
        loop {
            match client.socket.next().await {
                None | Some(Err(_) | Ok(Message::Close(_))) => return,
                Some(Ok(_)) => {}
            }
        }
    })
    .await;
    assert!(ended.is_ok(), "an oversized message did not end the session");
    Ok(())
}

#[tokio::test]
async fn session_byte_budget_closes_a_session_that_queues_too_much() -> TestResult {
    let limits = Limits { session_byte_budget: BUDGET_BYTES, ..Limits::DEFAULT };
    let server = TestServer::with_limits(Policy::loopback_allowed(), limits).await?;
    let (target, _accepted) = observed_listener(Some(SMALL_RECEIVE_BUFFER_BYTES))?;
    let mut client = Client::open(&server).await?;
    client.connect_stream(1, StreamKind::Tcp, LOOPBACK, target.port()).await?;
    let payload = vec![UPLOAD_BYTE; FULL_PACKET_BYTES];
    for _ in 0..BUDGET_MAX_PACKETS {
        if client.send_data(1, &payload).await.is_err() {
            break;
        }
        if let Some(code) = client.ready_close_code() {
            assert_eq!(code, POLICY_CLOSE_CODE);
            return Ok(());
        }
    }
    assert_eq!(client.next_websocket_close_code().await?, POLICY_CLOSE_CODE);
    Ok(())
}

#[tokio::test]
async fn concurrent_session_cap_refuses_extra_upgrades_and_frees_slots() -> TestResult {
    let limits = Limits { max_sessions: 2, ..Limits::DEFAULT };
    let server = TestServer::with_limits(Policy::strict(), limits).await?;
    let origin = origin(&server);
    let mut first = Client::connect_with(server.address, WISP_PATH, Some(&origin)).await?;
    let _second = Client::connect_with(server.address, WISP_PATH, Some(&origin)).await?;
    let refused = Client::connect_with(server.address, WISP_PATH, Some(&origin)).await;
    assert_eq!(upgrade_status(refused), Some(SERVICE_UNAVAILABLE));
    first.socket.close(None).await?;
    drop(first);
    let reopened = timeout(TIMEOUT, async {
        loop {
            if Client::connect_with(server.address, WISP_PATH, Some(&origin)).await.is_ok() {
                return;
            }
            sleep(RETRY_INTERVAL).await;
        }
    })
    .await;
    assert!(reopened.is_ok(), "closing a session did not free its slot");
    Ok(())
}

const FLOOD_STREAM: StreamId = 2;
const PACKETS_BEFORE_GRANT: usize = 64;
const PACKETS_IN_FLIGHT: usize = 12;
const PATIENT_SEND_TIMEOUT: Duration = Duration::from_secs(120);
const PACKETS_AFTER_GRANT: usize = 128;
const FLOOD_STALL_PROBE: Duration = Duration::from_millis(300);

async fn read_packets(remote: &mut TcpStream, packets: usize) -> std::io::Result<usize> {
    let mut chunk = vec![0u8; FULL_PACKET_BYTES];
    let mut total = 0;
    while total < packets * FULL_PACKET_BYTES {
        let count = remote.read(&mut chunk).await?;
        if count == 0 {
            break;
        }
        total += count;
    }
    Ok(total)
}

async fn flood_until_stalled(mut remote: TcpStream, go: oneshot::Receiver<()>, stalled: oneshot::Sender<()>) {
    go.await.ok();
    let block = vec![UPLOAD_BYTE; FLOOD_BLOCK_BYTES];
    while timeout(FLOOD_STALL_PROBE, remote.write_all(&block)).await.is_ok_and(|written| written.is_ok()) {}
    stalled.send(()).ok();
    std::future::pending::<()>().await;
}

#[tokio::test]
async fn conforming_upload_survives_frames_in_flight_when_a_grant_is_computed() -> TestResult {
    let limits = Limits { send_timeout: PATIENT_SEND_TIMEOUT, ..Limits::DEFAULT };
    let server = TestServer::with_limits(Policy::loopback_allowed(), limits).await?;
    let (upload_target, mut upload_accepted) = observed_listener(Some(SMALL_RECEIVE_BUFFER_BYTES))?;
    let (flood_target, mut flood_accepted) = observed_listener(None)?;
    let mut client = Client::open(&server).await?;
    client.connect_stream(UPLOAD_STREAM, StreamKind::Tcp, LOOPBACK, upload_target.port()).await?;
    client.connect_stream(FLOOD_STREAM, StreamKind::Tcp, LOOPBACK, flood_target.port()).await?;
    let mut upload_remote = next_accepted(&mut upload_accepted).await?;
    let flood_remote = next_accepted(&mut flood_accepted).await?;
    let (go_sender, go) = oneshot::channel();
    let (stalled_sender, stalled) = oneshot::channel();
    let flooder = tokio::spawn(flood_until_stalled(flood_remote, go, stalled_sender));
    let (written_sender, written) = oneshot::channel::<()>();
    let (resume_sender, resume) = oneshot::channel::<()>();
    let total_packets = PACKETS_BEFORE_GRANT + PACKETS_IN_FLIGHT + PACKETS_AFTER_GRANT;
    let upload_task = tokio::spawn(async move {
        let mut total = read_packets(&mut upload_remote, PACKETS_BEFORE_GRANT).await?;
        written_sender.send(()).ok();
        resume.await.ok();
        total += read_packets(&mut upload_remote, total_packets - PACKETS_BEFORE_GRANT).await?;
        std::io::Result::Ok(total)
    });
    let payload = vec![UPLOAD_BYTE; FULL_PACKET_BYTES];
    for _ in 0..PACKETS_BEFORE_GRANT {
        client.send_data(UPLOAD_STREAM, &payload).await?;
    }
    timeout(TIMEOUT, written).await??;
    go_sender.send(()).map_err(|()| "flood task ended early")?;
    timeout(TIMEOUT, stalled).await??;
    for _ in 0..PACKETS_IN_FLIGHT {
        client.send_data(UPLOAD_STREAM, &payload).await?;
    }
    let mut credit = 0;
    while credit == 0 {
        let frame = client.next_frame().await?;
        match frame.packet {
            Packet::Continue { buffer_remaining } if frame.stream_id == UPLOAD_STREAM => {
                credit = buffer_remaining;
            }
            Packet::Close(reason) => {
                return Err(format!("stream {} closed: {reason:?}", frame.stream_id).into());
            }
            _ => {}
        }
    }
    assert_eq!(credit, INITIAL_CREDIT);
    while timeout(QUIET_PERIOD, client.next_frame()).await.is_ok() {}
    for _ in 0..PACKETS_AFTER_GRANT {
        client.send_data(UPLOAD_STREAM, &payload).await?;
    }
    sleep(QUIET_PERIOD).await;
    while let Some(frame) = client.ready_frame()? {
        assert!(
            !matches!(frame.packet, Packet::Close(_)) || frame.stream_id == FLOOD_STREAM,
            "upload stream {} was closed: {frame:?}",
            frame.stream_id
        );
    }
    resume_sender.send(()).map_err(|()| "upload task ended early")?;
    let received = timeout(TIMEOUT, upload_task).await???;
    flooder.abort();
    assert_eq!(received, total_packets * FULL_PACKET_BYTES);
    Ok(())
}

#[tokio::test]
async fn header_read_timeout_closes_slow_and_idle_connections() -> TestResult {
    let options = ServeOptions { header_read_timeout: SHORT_TIMEOUT, ..ServeOptions::DEFAULT };
    let server = TestServer::configured(Policy::strict(), Limits::DEFAULT, options).await?;
    let mut slow = TcpStream::connect(server.address).await?;
    slow.write_all(b"GET / HTTP/1.1\r\nHost: ").await?;
    let began = Instant::now();
    let mut sink = [0u8; 16];
    let outcome = timeout(TIMEOUT, slow.read(&mut sink)).await?;
    assert!(matches!(outcome, Ok(0) | Err(_)), "slow header connection stayed open: {outcome:?}");
    assert!(began.elapsed() < TIMEOUT);
    Ok(())
}

#[tokio::test]
async fn idle_keep_alive_connections_are_closed() -> TestResult {
    let options = ServeOptions { header_read_timeout: SHORT_TIMEOUT, ..ServeOptions::DEFAULT };
    let server = TestServer::configured(Policy::strict(), Limits::DEFAULT, options).await?;
    let mut connection = TcpStream::connect(server.address).await?;
    let request = format!("GET / HTTP/1.1\r\nHost: {}\r\n\r\n", server.address);
    connection.write_all(request.as_bytes()).await?;
    let mut received = Vec::new();
    let mut chunk = [0u8; 1024];
    while !received.ends_with(PAGE_HTML.as_bytes()) {
        let count = timeout(TIMEOUT, connection.read(&mut chunk)).await??;
        assert_ne!(count, 0, "connection closed before the response completed");
        received.extend_from_slice(&chunk[..count]);
    }
    let outcome = timeout(TIMEOUT, connection.read(&mut chunk)).await?;
    assert!(matches!(outcome, Ok(0) | Err(_)), "idle keep-alive connection stayed open: {outcome:?}");
    Ok(())
}

#[tokio::test]
async fn client_that_stops_reading_loses_its_session_after_the_send_deadline() -> TestResult {
    let limits = Limits { send_timeout: SHORT_TIMEOUT, ..Limits::DEFAULT };
    let server = TestServer::with_limits(Policy::loopback_allowed(), limits).await?;
    let (target, mut accepted) = observed_listener(None)?;
    let mut client = Client::open(&server).await?;
    client.connect_stream(1, StreamKind::Tcp, LOOPBACK, target.port()).await?;
    let mut remote = next_accepted(&mut accepted).await?;
    let block = vec![UPLOAD_BYTE; FLOOD_BLOCK_BYTES];
    let flooded = timeout(TIMEOUT, async {
        loop {
            if remote.write_all(&block).await.is_err() {
                return;
            }
        }
    })
    .await;
    assert!(flooded.is_ok(), "the session was not dropped although the client stopped reading");
    Ok(())
}

#[tokio::test]
async fn idle_tcp_stream_is_closed_but_active_stream_is_not() -> TestResult {
    let limits = Limits { relay_idle_timeout: SHORT_TIMEOUT, ..Limits::DEFAULT };
    let server = TestServer::with_limits(Policy::loopback_allowed(), limits).await?;
    let (idle_target, mut idle_accepted) = observed_listener(None)?;
    let (echo, _task) = echo_listener().await?;
    let mut client = Client::open(&server).await?;
    client.connect_stream(1, StreamKind::Tcp, LOOPBACK, idle_target.port()).await?;
    client.connect_stream(2, StreamKind::Tcp, LOOPBACK, echo.port()).await?;
    let idle_remote = next_accepted(&mut idle_accepted).await?;
    let mut idle_stream_closed = false;
    for round in 0..ACTIVITY_ROUNDS {
        client.send_data(2, &[UPLOAD_BYTE]).await?;
        sleep(ACTIVITY_INTERVAL).await;
        while let Some(frame) = client.ready_frame()? {
            assert!(
                !matches!(frame.packet, Packet::Close(_)) || frame.stream_id == 1,
                "active stream closed in round {round}"
            );
            idle_stream_closed |= frame == Frame::close(1, CloseReason::NetworkError);
        }
    }
    assert!(idle_stream_closed, "idle stream was not closed with the network error reason");
    assert_peer_dropped(idle_remote).await
}
