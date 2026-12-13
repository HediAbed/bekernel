use std::time::Duration;

use bekernel_server::{
    Policy,
    wisp::{
        frame::{CONTROL_STREAM_ID, CloseReason, Frame, Packet, StreamId, StreamKind},
        session::MAX_STREAMS_PER_CONNECTION,
    },
};
use bytes::Bytes;
use futures_util::SinkExt;
use tokio::{
    io::AsyncWriteExt,
    net::{TcpListener, UdpSocket},
    time::timeout,
};
use tokio_tungstenite::tungstenite::Message;

use crate::support::{LOOPBACK, TestResult, TestServer};

use crate::wisp_client::{
    Client, INITIAL_CREDIT, WISP_PATH, assert_peer_dropped, echo_listener, next_accepted, observed_listener,
    upgrade_status,
};

const CREDIT_INTERVAL: usize = 64;
const SMTP_PORT: u16 = 25;
const HTTP_PORT: u16 = 80;
const ARBITRARY_UDP_PORT: u16 = 5353;
const PUBLIC_ADDRESS: &str = "93.184.216.34";
const PRIVATE_ADDRESS: &str = "10.1.2.3";
const CREDIT_ROUNDS: usize = 3;
const LARGE_PAYLOAD_BYTES: usize = 40_000;
const PROTOCOL_CLOSE_CODE: u16 = 1002;
const QUIET_PERIOD: Duration = Duration::from_millis(300);
const OVERRUN_PAYLOAD_BYTES: usize = 64 * 1024;
const OVERRUN_MAX_PACKETS: usize = 4096;
const SMALL_RECEIVE_BUFFER_BYTES: u32 = 4096;

#[tokio::test]
async fn upgrade_without_origin_is_refused() -> TestResult {
    let server = TestServer::start(Policy::strict()).await?;
    let refused = Client::connect_with(server.address, WISP_PATH, None).await;
    assert_eq!(upgrade_status(refused), Some(403));
    Ok(())
}

#[tokio::test]
async fn upgrade_with_foreign_or_mismatched_origin_is_refused() -> TestResult {
    let server = TestServer::start(Policy::strict()).await?;
    let mismatched_port = format!("http://{LOOPBACK}:1");
    for origin in [
        "http://evil.example",
        "https://evil.example:443",
        "null",
        mismatched_port.as_str(),
        "http://localhost",
    ] {
        let refused = Client::connect_with(server.address, WISP_PATH, Some(origin)).await;
        assert_eq!(upgrade_status(refused), Some(403), "{origin}");
    }
    Ok(())
}

#[tokio::test]
async fn upgrade_on_any_other_path_is_not_found() -> TestResult {
    let server = TestServer::start(Policy::strict()).await?;
    let origin = format!("http://{}", server.address);
    for path in ["/wisp", "/wisp/extra", "/", "/image/layers.json", "/other"] {
        let refused = Client::connect_with(server.address, path, Some(&origin)).await;
        assert_eq!(upgrade_status(refused), Some(404), "{path}");
    }
    Ok(())
}

#[tokio::test]
async fn open_connection_starts_with_the_per_stream_buffer_size() -> TestResult {
    let server = TestServer::start(Policy::strict()).await?;
    Client::open(&server).await?;
    Ok(())
}

#[tokio::test]
async fn tcp_stream_echoes_data_and_grants_credit_every_half_buffer() -> TestResult {
    let server = TestServer::start(Policy::loopback_allowed()).await?;
    let (echo, _task) = echo_listener().await?;
    let mut client = Client::open(&server).await?;
    client.connect_stream(1, StreamKind::Tcp, LOOPBACK, echo.port()).await?;
    for round in 0..CREDIT_ROUNDS {
        for _ in 0..CREDIT_INTERVAL {
            client.send_data(1, b"x").await?;
        }
        let credits = client.collect_echo(1, CREDIT_INTERVAL).await?;
        assert_eq!(credits, [(1, INITIAL_CREDIT)], "round {round}");
    }
    Ok(())
}

#[tokio::test]
async fn tcp_stream_preserves_payload_bytes_in_both_directions() -> TestResult {
    let server = TestServer::start(Policy::loopback_allowed()).await?;
    let (echo, _task) = echo_listener().await?;
    let mut client = Client::open(&server).await?;
    client.connect_stream(9, StreamKind::Tcp, LOOPBACK, echo.port()).await?;
    let payload: Vec<u8> = (0..=255u8).cycle().take(LARGE_PAYLOAD_BYTES).collect();
    client.send_data(9, &payload).await?;
    let mut received = Vec::new();
    while received.len() < payload.len() {
        let frame = client.next_frame().await?;
        assert_eq!(frame.stream_id, 9);
        let Packet::Data(chunk) = frame.packet else {
            return Err("expected data".into());
        };
        received.extend_from_slice(&chunk);
    }
    assert_eq!(received, payload);
    Ok(())
}

#[tokio::test]
async fn client_close_drops_the_socket_without_a_reply() -> TestResult {
    let server = TestServer::start(Policy::loopback_allowed()).await?;
    let (target, mut accepted) = observed_listener(None)?;
    let (echo, _task) = echo_listener().await?;
    let mut client = Client::open(&server).await?;
    client.connect_stream(1, StreamKind::Tcp, LOOPBACK, target.port()).await?;
    let socket = next_accepted(&mut accepted).await?;
    client.send(&Frame::close(1, CloseReason::Voluntary)).await?;
    assert_peer_dropped(socket).await?;
    client.connect_stream(2, StreamKind::Tcp, LOOPBACK, echo.port()).await?;
    client.send_data(2, b"after").await?;
    let frame = client.next_frame().await?;
    assert_eq!(frame, Frame { stream_id: 2, packet: Packet::Data(Bytes::from_static(b"after")) });
    Ok(())
}

#[tokio::test]
async fn closing_the_websocket_drops_every_socket() -> TestResult {
    let server = TestServer::start(Policy::loopback_allowed()).await?;
    let (target, mut accepted) = observed_listener(None)?;
    let mut client = Client::open(&server).await?;
    client.connect_stream(1, StreamKind::Tcp, LOOPBACK, target.port()).await?;
    client.connect_stream(2, StreamKind::Tcp, LOOPBACK, target.port()).await?;
    let first = next_accepted(&mut accepted).await?;
    let second = next_accepted(&mut accepted).await?;
    client.socket.close(None).await?;
    drop(client);
    assert_peer_dropped(first).await?;
    assert_peer_dropped(second).await?;
    Ok(())
}

#[tokio::test]
async fn remote_close_is_reported_as_voluntary_after_the_data() -> TestResult {
    let server = TestServer::start(Policy::loopback_allowed()).await?;
    let (target, mut accepted) = observed_listener(None)?;
    let mut client = Client::open(&server).await?;
    client.connect_stream(3, StreamKind::Tcp, LOOPBACK, target.port()).await?;
    let mut remote = next_accepted(&mut accepted).await?;
    remote.write_all(b"bye").await?;
    drop(remote);
    let data = client.next_frame().await?;
    assert_eq!(data, Frame { stream_id: 3, packet: Packet::Data(Bytes::from_static(b"bye")) });
    client.expect_close(3, CloseReason::Voluntary).await
}

#[tokio::test]
async fn refused_connection_is_reported_as_0x44() -> TestResult {
    let server = TestServer::start(Policy::loopback_allowed()).await?;
    let closed_port = TcpListener::bind((LOOPBACK, 0)).await?.local_addr()?.port();
    let mut client = Client::open(&server).await?;
    client.connect_stream(4, StreamKind::Tcp, LOOPBACK, closed_port).await?;
    client.expect_close(4, CloseReason::Refused).await?;
    assert_eq!(CloseReason::Refused.byte(), 0x44);
    Ok(())
}

#[tokio::test]
async fn strict_policy_blocks_loopback_private_and_mapped_destinations() -> TestResult {
    let server = TestServer::start(Policy::strict()).await?;
    let (target, mut accepted) = observed_listener(None)?;
    let mut client = Client::open(&server).await?;
    let blocked =
        ["127.0.0.1", "localhost", "::1", "::ffff:127.0.0.1", "10.0.0.1", "192.168.1.1", "169.254.169.254"];
    for (index, host) in blocked.iter().enumerate() {
        let id = StreamId::try_from(index + 1)?;
        client.connect_stream(id, StreamKind::Tcp, host, target.port()).await?;
        client.expect_close(id, CloseReason::Blocked).await?;
    }
    assert!(timeout(QUIET_PERIOD, accepted.recv()).await.is_err(), "the blocked destination was contacted");
    assert_eq!(CloseReason::Blocked.byte(), 0x48);
    Ok(())
}

#[tokio::test]
async fn strict_policy_blocks_udp_to_loopback() -> TestResult {
    let server = TestServer::start(Policy::strict()).await?;
    let mut client = Client::open(&server).await?;
    client.connect_stream(1, StreamKind::Udp, LOOPBACK, ARBITRARY_UDP_PORT).await?;
    client.expect_close(1, CloseReason::Blocked).await
}

#[tokio::test]
async fn port_25_is_blocked_by_every_policy() -> TestResult {
    for policy in [Policy::strict(), Policy::loopback_allowed()] {
        let server = TestServer::start(policy).await?;
        let mut client = Client::open(&server).await?;
        client.connect_stream(1, StreamKind::Tcp, PUBLIC_ADDRESS, SMTP_PORT).await?;
        client.expect_close(1, CloseReason::Blocked).await?;
        client.connect_stream(2, StreamKind::Tcp, LOOPBACK, SMTP_PORT).await?;
        client.expect_close(2, CloseReason::Blocked).await?;
        client.connect_stream(3, StreamKind::Udp, PUBLIC_ADDRESS, SMTP_PORT).await?;
        client.expect_close(3, CloseReason::Blocked).await?;
    }
    Ok(())
}

#[tokio::test]
async fn private_ranges_stay_blocked_when_loopback_is_allowed() -> TestResult {
    let server = TestServer::start(Policy::loopback_allowed()).await?;
    let mut client = Client::open(&server).await?;
    client.connect_stream(1, StreamKind::Tcp, PRIVATE_ADDRESS, HTTP_PORT).await?;
    client.expect_close(1, CloseReason::Blocked).await
}

#[tokio::test]
async fn udp_stream_roundtrips_each_datagram() -> TestResult {
    let server = TestServer::start(Policy::loopback_allowed()).await?;
    let echo = UdpSocket::bind((LOOPBACK, 0)).await?;
    let port = echo.local_addr()?.port();
    tokio::spawn(async move {
        let mut buffer = vec![0u8; 2048];
        while let Ok((len, peer)) = echo.recv_from(&mut buffer).await {
            if echo.send_to(&buffer[..len], peer).await.is_err() {
                break;
            }
        }
    });
    let mut client = Client::open(&server).await?;
    client.connect_stream(5, StreamKind::Udp, LOOPBACK, port).await?;
    for datagram in [&b"ping"[..], b"a", b"longer datagram"] {
        client.send_data(5, datagram).await?;
        let frame = client.next_frame().await?;
        assert_eq!(frame, Frame { stream_id: 5, packet: Packet::Data(Bytes::copy_from_slice(datagram)) });
    }
    Ok(())
}

#[tokio::test]
async fn credit_overrun_is_closed_with_0x49() -> TestResult {
    let server = TestServer::start(Policy::loopback_allowed()).await?;
    let (target, _accepted) = observed_listener(Some(SMALL_RECEIVE_BUFFER_BYTES))?;
    let mut client = Client::open(&server).await?;
    client.connect_stream(1, StreamKind::Tcp, LOOPBACK, target.port()).await?;
    let payload = vec![7u8; OVERRUN_PAYLOAD_BYTES];
    for _ in 0..OVERRUN_MAX_PACKETS {
        client.send_data(1, &payload).await?;
        if let Some(frame) = client.ready_frame()?
            && matches!(frame.packet, Packet::Close(_))
        {
            assert_eq!(frame, Frame::close(1, CloseReason::Throttled));
            return Ok(());
        }
    }
    let (id, reason) = client.next_close().await?;
    assert_eq!((id, reason), (1, CloseReason::Throttled));
    assert_eq!(CloseReason::Throttled.byte(), 0x49);
    Ok(())
}

#[tokio::test]
async fn concurrent_stream_cap_is_enforced_with_0x49() -> TestResult {
    let server = TestServer::start(Policy::loopback_allowed()).await?;
    let (target, mut accepted) = observed_listener(None)?;
    let mut client = Client::open(&server).await?;
    for index in 0..MAX_STREAMS_PER_CONNECTION {
        let id = StreamId::try_from(index + 1)?;
        client.connect_stream(id, StreamKind::Tcp, LOOPBACK, target.port()).await?;
    }
    let mut held = Vec::new();
    for _ in 0..MAX_STREAMS_PER_CONNECTION {
        held.push(next_accepted(&mut accepted).await?);
    }
    let over_cap = StreamId::try_from(MAX_STREAMS_PER_CONNECTION + 1)?;
    client.connect_stream(over_cap, StreamKind::Tcp, LOOPBACK, target.port()).await?;
    client.expect_close(over_cap, CloseReason::Throttled).await?;
    client.send(&Frame::close(1, CloseReason::Voluntary)).await?;
    client.connect_stream(over_cap, StreamKind::Tcp, LOOPBACK, target.port()).await?;
    assert!(
        timeout(QUIET_PERIOD, client.next_frame()).await.is_err(),
        "slot freed by CLOSE was not reusable"
    );
    Ok(())
}

#[tokio::test]
async fn invalid_connect_payloads_are_closed_with_0x41() -> TestResult {
    let server = TestServer::start(Policy::loopback_allowed()).await?;
    let mut client = Client::open(&server).await?;
    let payloads: [(StreamId, &[u8]); 4] = [
        (5, &[0x01]),
        (6, &[0x03, 0x50, 0x00, b'a']),
        (7, &[0x01, 0x50, 0x00]),
        (8, &[0x01, 0x50, 0x00, 0xFF, 0xFE]),
    ];
    for (id, payload) in payloads {
        let mut wire = vec![0x01];
        wire.extend_from_slice(&id.to_le_bytes());
        wire.extend_from_slice(payload);
        client.send_raw(Bytes::from(wire)).await?;
        client.expect_close(id, CloseReason::InvalidInfo).await?;
    }
    assert_eq!(CloseReason::InvalidInfo.byte(), 0x41);
    Ok(())
}

#[tokio::test]
async fn reserved_and_duplicate_stream_ids_are_refused() -> TestResult {
    let server = TestServer::start(Policy::loopback_allowed()).await?;
    let (target, mut accepted) = observed_listener(None)?;
    let mut client = Client::open(&server).await?;
    client.connect_stream(CONTROL_STREAM_ID, StreamKind::Tcp, LOOPBACK, target.port()).await?;
    client.expect_close(CONTROL_STREAM_ID, CloseReason::InvalidInfo).await?;
    client.connect_stream(1, StreamKind::Tcp, LOOPBACK, target.port()).await?;
    let first = next_accepted(&mut accepted).await?;
    client.connect_stream(1, StreamKind::Tcp, LOOPBACK, target.port()).await?;
    client.expect_close(1, CloseReason::InvalidInfo).await?;
    assert_peer_dropped(first).await
}

#[tokio::test]
async fn data_for_unknown_streams_is_ignored() -> TestResult {
    let server = TestServer::start(Policy::loopback_allowed()).await?;
    let (echo, _task) = echo_listener().await?;
    let mut client = Client::open(&server).await?;
    client.send_data(42, b"nobody home").await?;
    client.send(&Frame::close(43, CloseReason::Voluntary)).await?;
    client.connect_stream(1, StreamKind::Tcp, LOOPBACK, echo.port()).await?;
    client.send_data(1, b"still alive").await?;
    let frame = client.next_frame().await?;
    assert_eq!(frame, Frame { stream_id: 1, packet: Packet::Data(Bytes::from_static(b"still alive")) });
    Ok(())
}

#[tokio::test]
async fn malformed_frames_end_the_session_with_a_protocol_close() -> TestResult {
    let server = TestServer::start(Policy::loopback_allowed()).await?;
    for wire in [&[0x02, 0x01][..], &[0x04, 1, 0, 0, 0], &[0x03, 1, 0, 0, 0, 9]] {
        let mut client = Client::open(&server).await?;
        client.send_raw(Bytes::copy_from_slice(wire)).await?;
        assert_eq!(client.next_websocket_close_code().await?, PROTOCOL_CLOSE_CODE, "{wire:?}");
    }
    Ok(())
}

#[tokio::test]
async fn unknown_frame_types_are_ignored() -> TestResult {
    let server = TestServer::start(Policy::loopback_allowed()).await?;
    let (echo, _task) = echo_listener().await?;
    let mut client = Client::open(&server).await?;
    for wire in [&[0x05, 0, 0, 0, 0, 2, 0][..], &[0x7F, 1, 0, 0, 0]] {
        client.send_raw(Bytes::copy_from_slice(wire)).await?;
    }
    client.connect_stream(1, StreamKind::Tcp, LOOPBACK, echo.port()).await?;
    client.send_data(1, b"after unknown").await?;
    let frame = client.next_frame().await?;
    assert_eq!(frame, Frame { stream_id: 1, packet: Packet::Data(Bytes::from_static(b"after unknown")) });
    Ok(())
}

#[tokio::test]
async fn text_messages_end_the_session_with_a_protocol_close() -> TestResult {
    let server = TestServer::start(Policy::loopback_allowed()).await?;
    let mut client = Client::open(&server).await?;
    client.socket.send(Message::text("hello")).await?;
    assert_eq!(client.next_websocket_close_code().await?, PROTOCOL_CLOSE_CODE);
    Ok(())
}
