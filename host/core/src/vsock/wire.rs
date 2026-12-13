use crate::bytes::{u16_at, u32_at, u64_at};

pub const HOST_CID: u64 = 2;
pub const HEADER_BYTES: usize = 44;
pub const TYPE_STREAM: u16 = 1;
pub const OP_REQUEST: u16 = 1;
pub const OP_RESPONSE: u16 = 2;
pub const OP_RST: u16 = 3;
pub const OP_SHUTDOWN: u16 = 4;
pub const OP_RW: u16 = 5;
pub const OP_CREDIT_UPDATE: u16 = 6;
pub const OP_CREDIT_REQUEST: u16 = 7;
pub const SHUTDOWN_RECEIVE: u32 = 1;
pub const SHUTDOWN_SEND: u32 = 2;
const SRC_CID_AT: usize = 0;
const DST_CID_AT: usize = 8;
const SRC_PORT_AT: usize = 16;
const DST_PORT_AT: usize = 20;
const LENGTH_AT: usize = 24;
const TYPE_AT: usize = 28;
const OP_AT: usize = 30;
const FLAGS_AT: usize = 32;
const BUF_ALLOC_AT: usize = 36;
const FWD_CNT_AT: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub src_cid: u64,
    pub dst_cid: u64,
    pub src_port: u32,
    pub dst_port: u32,
    pub length: u32,
    pub kind: u16,
    pub op: u16,
    pub flags: u32,
    pub buf_alloc: u32,
    pub fwd_cnt: u32,
}

impl Header {
    #[must_use]
    pub fn decode(packet: &[u8]) -> Option<Self> {
        (packet.len() >= HEADER_BYTES).then(|| Self {
            src_cid: u64_at(packet, SRC_CID_AT),
            dst_cid: u64_at(packet, DST_CID_AT),
            src_port: u32_at(packet, SRC_PORT_AT),
            dst_port: u32_at(packet, DST_PORT_AT),
            length: u32_at(packet, LENGTH_AT),
            kind: u16_at(packet, TYPE_AT),
            op: u16_at(packet, OP_AT),
            flags: u32_at(packet, FLAGS_AT),
            buf_alloc: u32_at(packet, BUF_ALLOC_AT),
            fwd_cnt: u32_at(packet, FWD_CNT_AT),
        })
    }

    #[must_use]
    pub fn encode(&self, payload: &[u8]) -> Vec<u8> {
        let mut packet = vec![0; HEADER_BYTES];
        packet[SRC_CID_AT..SRC_CID_AT + size_of::<u64>()].copy_from_slice(&self.src_cid.to_le_bytes());
        packet[DST_CID_AT..DST_CID_AT + size_of::<u64>()].copy_from_slice(&self.dst_cid.to_le_bytes());
        packet[SRC_PORT_AT..DST_PORT_AT].copy_from_slice(&self.src_port.to_le_bytes());
        packet[DST_PORT_AT..LENGTH_AT].copy_from_slice(&self.dst_port.to_le_bytes());
        let length = u32::try_from(payload.len()).unwrap_or(u32::MAX);
        packet[LENGTH_AT..TYPE_AT].copy_from_slice(&length.to_le_bytes());
        packet[TYPE_AT..OP_AT].copy_from_slice(&self.kind.to_le_bytes());
        packet[OP_AT..FLAGS_AT].copy_from_slice(&self.op.to_le_bytes());
        packet[FLAGS_AT..BUF_ALLOC_AT].copy_from_slice(&self.flags.to_le_bytes());
        packet[BUF_ALLOC_AT..FWD_CNT_AT].copy_from_slice(&self.buf_alloc.to_le_bytes());
        packet[FWD_CNT_AT..HEADER_BYTES].copy_from_slice(&self.fwd_cnt.to_le_bytes());
        packet.extend_from_slice(payload);
        packet
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_survives_an_encode_and_a_decode() {
        let header = Header {
            src_cid: 3,
            dst_cid: HOST_CID,
            src_port: 1022,
            dst_port: 49152,
            length: 4,
            kind: TYPE_STREAM,
            op: OP_RW,
            flags: 7,
            buf_alloc: 262_144,
            fwd_cnt: 99,
        };
        let packet = header.encode(b"data");
        assert_eq!(packet.len(), HEADER_BYTES + 4);
        assert_eq!(Header::decode(&packet), Some(header));
        assert_eq!(&packet[HEADER_BYTES..], b"data");
    }

    #[test]
    fn a_packet_shorter_than_a_header_has_none() {
        assert_eq!(Header::decode(&[0; HEADER_BYTES - 1]), None);
    }
}
