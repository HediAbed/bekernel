use bytes::{Buf, BufMut, Bytes, BytesMut};
use thiserror::Error;

use super::host;

pub type StreamId = u32;

pub const CONTROL_STREAM_ID: StreamId = 0;
pub const HEADER_LEN: usize = 5;

const TYPE_CONNECT: u8 = 0x01;
const TYPE_DATA: u8 = 0x02;
const TYPE_CONTINUE: u8 = 0x03;
const TYPE_CLOSE: u8 = 0x04;

const STREAM_TYPE_TCP: u8 = 0x01;
const STREAM_TYPE_UDP: u8 = 0x02;

const CONNECT_FIXED_LEN: usize = 3;
const CONTINUE_PAYLOAD_LEN: usize = 4;
const CLOSE_PAYLOAD_LEN: usize = 1;

const REASON_UNKNOWN: u8 = 0x01;
const REASON_VOLUNTARY: u8 = 0x02;
const REASON_NETWORK_ERROR: u8 = 0x03;
const REASON_INVALID_INFO: u8 = 0x41;
const REASON_UNREACHABLE: u8 = 0x42;
const REASON_CONNECT_TIMEOUT: u8 = 0x43;
const REASON_REFUSED: u8 = 0x44;
const REASON_BLOCKED: u8 = 0x48;
const REASON_THROTTLED: u8 = 0x49;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamKind {
    Tcp,
    Udp,
}

impl StreamKind {
    const fn byte(self) -> u8 {
        match self {
            Self::Tcp => STREAM_TYPE_TCP,
            Self::Udp => STREAM_TYPE_UDP,
        }
    }

    const fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            STREAM_TYPE_TCP => Some(Self::Tcp),
            STREAM_TYPE_UDP => Some(Self::Udp),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    Unknown,
    Voluntary,
    NetworkError,
    InvalidInfo,
    Unreachable,
    ConnectTimeout,
    Refused,
    Blocked,
    Throttled,
}

impl CloseReason {
    #[must_use]
    pub const fn byte(self) -> u8 {
        match self {
            Self::Unknown => REASON_UNKNOWN,
            Self::Voluntary => REASON_VOLUNTARY,
            Self::NetworkError => REASON_NETWORK_ERROR,
            Self::InvalidInfo => REASON_INVALID_INFO,
            Self::Unreachable => REASON_UNREACHABLE,
            Self::ConnectTimeout => REASON_CONNECT_TIMEOUT,
            Self::Refused => REASON_REFUSED,
            Self::Blocked => REASON_BLOCKED,
            Self::Throttled => REASON_THROTTLED,
        }
    }

    #[must_use]
    pub const fn from_byte(byte: u8) -> Self {
        match byte {
            REASON_VOLUNTARY => Self::Voluntary,
            REASON_NETWORK_ERROR => Self::NetworkError,
            REASON_INVALID_INFO => Self::InvalidInfo,
            REASON_UNREACHABLE => Self::Unreachable,
            REASON_CONNECT_TIMEOUT => Self::ConnectTimeout,
            REASON_REFUSED => Self::Refused,
            REASON_BLOCKED => Self::Blocked,
            REASON_THROTTLED => Self::Throttled,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destination {
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Packet {
    Connect { kind: StreamKind, destination: Destination },
    Data(Bytes),
    Continue { buffer_remaining: u32 },
    Close(CloseReason),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub stream_id: StreamId,
    pub packet: Packet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum FrameError {
    #[error("frame of {len} bytes is shorter than the {HEADER_LEN} byte header")]
    TooShort { len: usize },
    #[error("unknown frame type {0:#04x}")]
    UnknownType(u8),
    #[error("invalid CONNECT payload for stream {stream_id}")]
    InvalidConnect { stream_id: StreamId },
    #[error("CONTINUE payload must be {CONTINUE_PAYLOAD_LEN} bytes")]
    InvalidContinue,
    #[error("CLOSE payload must be {CLOSE_PAYLOAD_LEN} byte")]
    InvalidClose,
}

impl Frame {
    #[must_use]
    pub const fn close(stream_id: StreamId, reason: CloseReason) -> Self {
        Self { stream_id, packet: Packet::Close(reason) }
    }

    #[must_use]
    pub const fn credit(stream_id: StreamId, buffer_remaining: u32) -> Self {
        Self { stream_id, packet: Packet::Continue { buffer_remaining } }
    }

    pub fn decode(mut bytes: Bytes) -> Result<Self, FrameError> {
        let len = bytes.len();
        let too_short = |_| FrameError::TooShort { len };
        let type_byte = bytes.try_get_u8().map_err(too_short)?;
        let stream_id = bytes.try_get_u32_le().map_err(too_short)?;
        let packet = match type_byte {
            TYPE_CONNECT => decode_connect(stream_id, bytes)?,
            TYPE_DATA => Packet::Data(bytes),
            TYPE_CONTINUE => decode_continue(bytes)?,
            TYPE_CLOSE => decode_close(&bytes)?,
            other => return Err(FrameError::UnknownType(other)),
        };
        Ok(Self { stream_id, packet })
    }

    #[must_use]
    pub fn encode(&self) -> Bytes {
        let mut buffer = BytesMut::with_capacity(HEADER_LEN + self.packet.payload_len());
        buffer.put_u8(self.packet.type_byte());
        buffer.put_u32_le(self.stream_id);
        match &self.packet {
            Packet::Connect { kind, destination } => {
                buffer.put_u8(kind.byte());
                buffer.put_u16_le(destination.port);
                buffer.put_slice(destination.host.as_bytes());
            }
            Packet::Data(payload) => buffer.put_slice(payload),
            Packet::Continue { buffer_remaining } => buffer.put_u32_le(*buffer_remaining),
            Packet::Close(reason) => buffer.put_u8(reason.byte()),
        }
        buffer.freeze()
    }
}

impl Packet {
    const fn type_byte(&self) -> u8 {
        match self {
            Self::Connect { .. } => TYPE_CONNECT,
            Self::Data(_) => TYPE_DATA,
            Self::Continue { .. } => TYPE_CONTINUE,
            Self::Close(_) => TYPE_CLOSE,
        }
    }

    fn payload_len(&self) -> usize {
        match self {
            Self::Connect { destination, .. } => CONNECT_FIXED_LEN + destination.host.len(),
            Self::Data(payload) => payload.len(),
            Self::Continue { .. } => CONTINUE_PAYLOAD_LEN,
            Self::Close(_) => CLOSE_PAYLOAD_LEN,
        }
    }
}

#[must_use]
pub fn data_buffer(stream_id: StreamId, payload_capacity: usize) -> BytesMut {
    let mut buffer = BytesMut::with_capacity(HEADER_LEN + payload_capacity);
    buffer.put_u8(TYPE_DATA);
    buffer.put_u32_le(stream_id);
    buffer
}

#[must_use]
pub fn encode_data(stream_id: StreamId, payload: &[u8]) -> Bytes {
    let mut buffer = data_buffer(stream_id, payload.len());
    buffer.put_slice(payload);
    buffer.freeze()
}

fn decode_connect(stream_id: StreamId, mut payload: Bytes) -> Result<Packet, FrameError> {
    let invalid = |_| FrameError::InvalidConnect { stream_id };
    let kind = StreamKind::from_byte(payload.try_get_u8().map_err(invalid)?)
        .ok_or(FrameError::InvalidConnect { stream_id })?;
    let port = payload.try_get_u16_le().map_err(invalid)?;
    let host = std::str::from_utf8(&payload)
        .ok()
        .filter(|host| host::is_valid(host))
        .ok_or(FrameError::InvalidConnect { stream_id })?;
    Ok(Packet::Connect { kind, destination: Destination { host: host.to_owned(), port } })
}

fn decode_continue(mut payload: Bytes) -> Result<Packet, FrameError> {
    if payload.len() != CONTINUE_PAYLOAD_LEN {
        return Err(FrameError::InvalidContinue);
    }
    Ok(Packet::Continue { buffer_remaining: payload.get_u32_le() })
}

fn decode_close(payload: &[u8]) -> Result<Packet, FrameError> {
    match payload {
        &[reason] => Ok(Packet::Close(CloseReason::from_byte(reason))),
        _ => Err(FrameError::InvalidClose),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_REASONS: [CloseReason; 9] = [
        CloseReason::Unknown,
        CloseReason::Voluntary,
        CloseReason::NetworkError,
        CloseReason::InvalidInfo,
        CloseReason::Unreachable,
        CloseReason::ConnectTimeout,
        CloseReason::Refused,
        CloseReason::Blocked,
        CloseReason::Throttled,
    ];

    fn connect(kind: StreamKind, host: &str, port: u16) -> Frame {
        Frame {
            stream_id: 7,
            packet: Packet::Connect { kind, destination: Destination { host: host.to_owned(), port } },
        }
    }

    fn roundtrip(frame: &Frame) -> Result<Frame, FrameError> {
        Frame::decode(frame.encode())
    }

    #[test]
    fn connect_roundtrips_for_both_stream_kinds() {
        for kind in [StreamKind::Tcp, StreamKind::Udp] {
            let frame = connect(kind, "example.com", 443);
            assert_eq!(roundtrip(&frame), Ok(frame));
        }
    }

    #[test]
    fn data_roundtrips_including_empty_and_binary_payloads() {
        for payload in [&b""[..], b"hello", &[0, 255, 1, 254]] {
            let frame = Frame { stream_id: 9, packet: Packet::Data(Bytes::copy_from_slice(payload)) };
            assert_eq!(roundtrip(&frame), Ok(frame));
        }
    }

    #[test]
    fn continue_roundtrips() {
        let frame = Frame::credit(CONTROL_STREAM_ID, 128);
        assert_eq!(roundtrip(&frame), Ok(frame));
    }

    #[test]
    fn close_roundtrips_for_every_reason() {
        for reason in ALL_REASONS {
            let frame = Frame::close(3, reason);
            assert_eq!(roundtrip(&frame), Ok(frame));
        }
    }

    #[test]
    fn wire_layout_is_type_then_little_endian_stream_id_then_payload() {
        let encoded = connect(StreamKind::Tcp, "ab", 0x1F90).encode();
        assert_eq!(&encoded[..], &[0x01, 0x07, 0, 0, 0, 0x01, 0x90, 0x1F, b'a', b'b']);
        let credit = Frame::credit(0x0102_0304, 0x0A0B_0C0D).encode();
        assert_eq!(&credit[..], &[0x03, 0x04, 0x03, 0x02, 0x01, 0x0D, 0x0C, 0x0B, 0x0A]);
        assert_eq!(&Frame::close(1, CloseReason::Blocked).encode()[..], &[0x04, 1, 0, 0, 0, 0x48]);
    }

    #[test]
    fn close_reason_bytes_match_the_protocol_table() {
        let expected = [0x01, 0x02, 0x03, 0x41, 0x42, 0x43, 0x44, 0x48, 0x49];
        let actual = ALL_REASONS.map(CloseReason::byte);
        assert_eq!(actual, expected);
    }

    #[test]
    fn unknown_close_reason_byte_decodes_as_unknown() {
        let wire = Bytes::from_static(&[0x04, 1, 0, 0, 0, 0xEE]);
        assert_eq!(Frame::decode(wire), Ok(Frame::close(1, CloseReason::Unknown)));
    }

    #[test]
    fn frames_shorter_than_the_header_are_rejected() {
        for wire in [&b""[..], &[0x02], &[0x02, 0, 0, 0]] {
            assert_eq!(
                Frame::decode(Bytes::copy_from_slice(wire)),
                Err(FrameError::TooShort { len: wire.len() })
            );
        }
    }

    #[test]
    fn unknown_frame_type_is_rejected() {
        assert_eq!(
            Frame::decode(Bytes::from_static(&[0x7F, 1, 0, 0, 0])),
            Err(FrameError::UnknownType(0x7F))
        );
        assert_eq!(
            Frame::decode(Bytes::from_static(&[0x00, 1, 0, 0, 0])),
            Err(FrameError::UnknownType(0x00))
        );
    }

    #[test]
    fn malformed_connect_payloads_are_rejected_with_their_stream_id() {
        let invalid = FrameError::InvalidConnect { stream_id: 5 };
        let payloads: [&[u8]; 6] = [
            &[],
            &[0x01],
            &[0x01, 0x50],
            &[0x01, 0x50, 0x00],
            &[0x03, 0x50, 0x00, b'a'],
            &[0x01, 0x50, 0x00, 0xFF, 0xFE],
        ];
        for payload in payloads {
            let mut wire = vec![TYPE_CONNECT, 5, 0, 0, 0];
            wire.extend_from_slice(payload);
            assert_eq!(Frame::decode(Bytes::from(wire)), Err(invalid), "{payload:?}");
        }
    }

    #[test]
    fn connect_hosts_that_are_not_ip_literals_or_ldh_names_are_rejected() {
        let invalid = FrameError::InvalidConnect { stream_id: 5 };
        let long_host = "a".repeat(254);
        let hosts = [
            "bad host",
            "exa\0mple.com",
            "-a.example",
            "a..example",
            "example.com.",
            "[::1]",
            "1.2.3",
            "caf\u{e9}.example",
        ];
        for host in hosts.iter().copied().chain(std::iter::once(long_host.as_str())) {
            let mut wire = vec![TYPE_CONNECT, 5, 0, 0, 0, STREAM_TYPE_TCP, 0x50, 0x00];
            wire.extend_from_slice(host.as_bytes());
            assert_eq!(Frame::decode(Bytes::from(wire)), Err(invalid), "{host:?}");
        }
    }

    #[test]
    fn connect_accepts_ip_literals_and_ldh_names() {
        for host in ["8.8.8.8", "2606:4700:4700::1111", "example.com", "xn--bcher-kva.example", "localhost"] {
            let frame = connect(StreamKind::Tcp, host, 443);
            assert_eq!(roundtrip(&frame), Ok(frame), "{host}");
        }
    }

    #[test]
    fn malformed_continue_and_close_payloads_are_rejected() {
        assert_eq!(
            Frame::decode(Bytes::from_static(&[TYPE_CONTINUE, 1, 0, 0, 0, 1, 2, 3])),
            Err(FrameError::InvalidContinue)
        );
        assert_eq!(
            Frame::decode(Bytes::from_static(&[TYPE_CONTINUE, 1, 0, 0, 0, 1, 2, 3, 4, 5])),
            Err(FrameError::InvalidContinue)
        );
        assert_eq!(
            Frame::decode(Bytes::from_static(&[TYPE_CLOSE, 1, 0, 0, 0])),
            Err(FrameError::InvalidClose)
        );
        assert_eq!(
            Frame::decode(Bytes::from_static(&[TYPE_CLOSE, 1, 0, 0, 0, 2, 2])),
            Err(FrameError::InvalidClose)
        );
    }

    #[test]
    fn data_buffer_and_encode_data_agree_with_the_generic_encoder() {
        let payload = b"abc";
        let generic = Frame { stream_id: 12, packet: Packet::Data(Bytes::from_static(payload)) }.encode();
        assert_eq!(encode_data(12, payload), generic);
        let mut buffer = data_buffer(12, payload.len());
        buffer.put_slice(payload);
        assert_eq!(buffer.freeze(), generic);
    }
}
