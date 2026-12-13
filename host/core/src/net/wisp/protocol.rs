pub const PACKET_CONNECT: u8 = 0x01;
pub const PACKET_DATA: u8 = 0x02;
pub const PACKET_CONTINUE: u8 = 0x03;
pub const PACKET_CLOSE: u8 = 0x04;

pub const STREAM_TCP: u8 = 0x01;
pub const STREAM_UDP: u8 = 0x02;

pub const CLOSE_UNSPECIFIED: u8 = 0x01;
pub const CLOSE_VOLUNTARY: u8 = 0x02;
pub const CLOSE_NETWORK_ERROR: u8 = 0x03;
pub const CLOSE_INVALID_INFO: u8 = 0x41;
pub const CLOSE_HOST_UNREACHABLE: u8 = 0x42;
pub const CLOSE_CONNECT_TIMED_OUT: u8 = 0x43;
pub const CLOSE_CONNECTION_REFUSED: u8 = 0x44;
pub const CLOSE_TRANSFER_TIMED_OUT: u8 = 0x47;
pub const CLOSE_BLOCKED: u8 = 0x48;
pub const CLOSE_THROTTLED: u8 = 0x49;

pub const MAX_DATA_PACKET: usize = 64 * 1024;
pub const HEADER_BYTES: usize = 5;
const STREAM_ID_AT: usize = 1;
const CREDIT_AT: usize = 5;
const CONTINUE_PACKET_BYTES: usize = 9;
const CLOSE_REASON_AT: usize = 5;
const CONNECT_HEADER_BYTES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Packet<'a> {
    pub kind: u8,
    pub stream: u32,
    pub body: &'a [u8],
}

#[must_use]
pub fn close_reason_text(reason: u8) -> String {
    let known = match reason {
        CLOSE_UNSPECIFIED => "unspecified",
        CLOSE_NETWORK_ERROR => "network error",
        CLOSE_INVALID_INFO => "invalid info",
        CLOSE_HOST_UNREACHABLE => "host unreachable",
        CLOSE_CONNECT_TIMED_OUT => "connect timed out",
        CLOSE_CONNECTION_REFUSED => "connection refused",
        CLOSE_TRANSFER_TIMED_OUT => "transfer timed out",
        CLOSE_BLOCKED => "blocked by the proxy",
        CLOSE_THROTTLED => "throttled",
        other => return format!("close reason 0x{other:x}"),
    };
    known.to_owned()
}

#[must_use]
pub fn encode_header(kind: u8, stream: u32, payload_bytes: usize) -> Vec<u8> {
    let mut packet = Vec::with_capacity(HEADER_BYTES + payload_bytes);
    packet.push(kind);
    packet.extend_from_slice(&stream.to_le_bytes());
    packet
}

#[must_use]
pub fn encode_connect(stream: u32, stream_kind: u8, host: &str, port: u16) -> Vec<u8> {
    let mut packet = encode_header(PACKET_CONNECT, stream, CONNECT_HEADER_BYTES + host.len());
    packet.push(stream_kind);
    packet.extend_from_slice(&port.to_le_bytes());
    packet.extend_from_slice(host.as_bytes());
    packet
}

#[must_use]
pub fn encode_close(stream: u32) -> Vec<u8> {
    let mut packet = encode_header(PACKET_CLOSE, stream, 1);
    packet.push(CLOSE_VOLUNTARY);
    packet
}

#[must_use]
pub fn encode_data(stream: u32, chunks: &[Vec<u8>]) -> Vec<u8> {
    let total: usize = chunks.iter().map(Vec::len).sum();
    let mut packet = encode_header(PACKET_DATA, stream, total);
    for chunk in chunks {
        packet.extend_from_slice(chunk);
    }
    packet
}

#[must_use]
pub fn decode(bytes: &[u8]) -> Option<Packet<'_>> {
    if bytes.len() < HEADER_BYTES {
        return None;
    }
    let mut stream = [0; size_of::<u32>()];
    stream.copy_from_slice(&bytes[STREAM_ID_AT..HEADER_BYTES]);
    Some(Packet { kind: bytes[0], stream: u32::from_le_bytes(stream), body: &bytes[HEADER_BYTES..] })
}

#[must_use]
pub fn continue_credit(bytes: &[u8]) -> Option<u32> {
    let packet = decode(bytes)?;
    if packet.kind != PACKET_CONTINUE || bytes.len() < CONTINUE_PACKET_BYTES {
        return None;
    }
    let mut credit = [0; size_of::<u32>()];
    credit.copy_from_slice(&bytes[CREDIT_AT..CONTINUE_PACKET_BYTES]);
    Some(u32::from_le_bytes(credit))
}

#[must_use]
pub fn close_reason(bytes: &[u8]) -> u8 {
    bytes.get(CLOSE_REASON_AT).copied().unwrap_or(CLOSE_UNSPECIFIED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connect_is_the_type_the_stream_the_kind_the_port_and_the_name() {
        let packet = encode_connect(7, STREAM_TCP, "example.org", 443);
        assert_eq!(&packet[..HEADER_BYTES], [PACKET_CONNECT, 7, 0, 0, 0]);
        assert_eq!(&packet[HEADER_BYTES..HEADER_BYTES + 3], [STREAM_TCP, 0xbb, 0x01]);
        assert_eq!(&packet[HEADER_BYTES + 3..], b"example.org");
    }

    #[test]
    fn a_close_from_the_client_is_voluntary() {
        assert_eq!(encode_close(0x0102_0304), [PACKET_CLOSE, 4, 3, 2, 1, CLOSE_VOLUNTARY]);
    }

    #[test]
    fn data_chunks_are_joined_behind_one_header() {
        let packet = encode_data(5, &[b"ab".to_vec(), b"cde".to_vec()]);
        assert_eq!(packet, [&[PACKET_DATA, 5, 0, 0, 0][..], b"abcde"].concat());
    }

    #[test]
    fn a_packet_shorter_than_its_header_has_no_meaning() {
        assert_eq!(decode(&[PACKET_DATA, 1, 0, 0]), None);
        let packet = decode(&[PACKET_DATA, 9, 0, 0, 0, 1, 2]).unwrap();
        assert_eq!((packet.kind, packet.stream, packet.body), (PACKET_DATA, 9, [1, 2].as_slice()));
    }

    #[test]
    fn a_continue_carries_its_credit_only_when_it_is_whole() {
        let whole = [PACKET_CONTINUE, 0, 0, 0, 0, 0x10, 0, 0, 0];
        assert_eq!(continue_credit(&whole), Some(16));
        assert_eq!(continue_credit(&whole[..8]), None);
        assert_eq!(continue_credit(&[PACKET_DATA, 0, 0, 0, 0, 1, 0, 0, 0]), None);
    }

    #[test]
    fn a_close_without_a_reason_is_unspecified() {
        assert_eq!(close_reason(&[PACKET_CLOSE, 1, 0, 0, 0]), CLOSE_UNSPECIFIED);
        assert_eq!(close_reason(&[PACKET_CLOSE, 1, 0, 0, 0, CLOSE_BLOCKED]), CLOSE_BLOCKED);
    }

    #[test]
    fn reasons_have_the_texts_the_guest_logs_know() {
        assert_eq!(close_reason_text(CLOSE_CONNECTION_REFUSED), "connection refused");
        assert_eq!(close_reason_text(CLOSE_BLOCKED), "blocked by the proxy");
        assert_eq!(close_reason_text(0x7f), "close reason 0x7f");
    }
}
