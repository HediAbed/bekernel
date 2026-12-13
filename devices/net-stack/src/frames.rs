use crate::addr::{BROADCAST_MAC, GATEWAY_MAC, MAC_LEN};
use crate::core::Core;
use crate::env::Env;
use crate::flow::Flow;
use crate::proto::{
    ACK, DEFAULT_TTL, DONT_FRAGMENT, ETH_HEADER, ETH_SOURCE, ETH_TYPE, ETHER_IPV4, FRAME_ICMP,
    FRAME_ICMP_CHECKSUM, FRAME_ICMP_MTU, FRAME_TCP_ACK, FRAME_TCP_CHECKSUM, FRAME_TCP_DPORT,
    FRAME_TCP_OFFSET, FRAME_TCP_OPTIONS, FRAME_TCP_SEQ, FRAME_TCP_SPORT, FRAME_TCP_WINDOW,
    FRAME_UDP_CHECKSUM, FRAME_UDP_DPORT, FRAME_UDP_LENGTH, FRAME_UDP_PAYLOAD, FRAME_UDP_SPORT,
    ICMP_CODE_HOST, ICMP_ECHO_REPLY, ICMP_HEADER, ICMP_UNREACHABLE, IP_CHECKSUM, IP_DESTINATION, IP_END,
    IP_FRAGMENT, IP_HEADER, IP_ID, IP_SOURCE, IP_TOTAL, IP_TTL, IP_VERSION, IP_VERSION_HEADER, PROTO_ICMP,
    PROTO_TCP, PROTO_UDP, TCP_HEADER, TCP_OFFSET_SHIFT, TCP_OFFSET_UNIT, UDP_HEADER,
};
use crate::queue::ByteQueue;
use crate::wire::{fold, low16, pseudo_header_sum, put, put16, put32, sub, sum16, widen};

const ZERO_UDP_CHECKSUM: u16 = 0xffff;

#[derive(Debug, Clone, Copy)]
pub struct TcpOut {
    pub remote: u32,
    pub remote_port: u16,
    pub guest_port: u16,
    pub rcv_nxt: u32,
    pub snd_una: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct TcpSegment<'a> {
    pub flags: u8,
    pub seq: u32,
    pub payload_len: usize,
    pub options: &'a [u8],
    pub window: u16,
}

impl Core {
    pub fn emit(&self, env: &mut impl Env, frame: Vec<u8>) -> Flow {
        self.stats.tx.bump();
        env.emit(frame)
    }

    pub fn ip_frame(&self, source: u32, destination: u32, protocol: u8, l4_len: usize) -> Vec<u8> {
        self.ip_frame_to(source, destination, protocol, l4_len, self.guest_mac())
    }

    fn ip_frame_to(
        &self,
        source: u32,
        destination: u32,
        protocol: u8,
        l4_len: usize,
        destination_mac: [u8; MAC_LEN],
    ) -> Vec<u8> {
        let mut frame = vec![0; IP_END + l4_len];
        put(&mut frame, 0, &destination_mac);
        put(&mut frame, ETH_SOURCE, &GATEWAY_MAC);
        put16(&mut frame, ETH_TYPE, ETHER_IPV4);
        put(&mut frame, IP_VERSION, &[IP_VERSION_HEADER]);
        put16(&mut frame, IP_TOTAL, low16(widen(IP_HEADER + l4_len)));
        put16(&mut frame, IP_ID, self.next_ip_id());
        put16(&mut frame, IP_FRAGMENT, DONT_FRAGMENT);
        put(&mut frame, IP_TTL, &[DEFAULT_TTL, protocol]);
        put32(&mut frame, IP_SOURCE, source);
        put32(&mut frame, IP_DESTINATION, destination);
        let checksum = fold(sum16(sub(&frame, ETH_HEADER, IP_END), 0));
        put16(&mut frame, IP_CHECKSUM, checksum);
        frame
    }

    fn l4_checksum(frame: &[u8], source: u32, destination: u32, protocol: u8, length: usize) -> u16 {
        let seed = pseudo_header_sum(source, destination, protocol, length);
        fold(sum16(sub(frame, IP_END, IP_END + length), seed))
    }

    pub fn udp_frame(&self, route: (u32, u16, u32, u16), payload: &[u8], mac: [u8; MAC_LEN]) -> Vec<u8> {
        let (source, source_port, destination, destination_port) = route;
        let length = UDP_HEADER + payload.len();
        let mut frame = self.ip_frame_to(source, destination, PROTO_UDP, length, mac);
        put16(&mut frame, FRAME_UDP_SPORT, source_port);
        put16(&mut frame, FRAME_UDP_DPORT, destination_port);
        put16(&mut frame, FRAME_UDP_LENGTH, low16(widen(length)));
        put(&mut frame, FRAME_UDP_PAYLOAD, payload);
        let checksum = Self::l4_checksum(&frame, source, destination, PROTO_UDP, length);
        put16(&mut frame, FRAME_UDP_CHECKSUM, if checksum == 0 { ZERO_UDP_CHECKSUM } else { checksum });
        frame
    }

    pub fn send_udp(
        &self,
        env: &mut impl Env,
        route: (u32, u16, u32, u16),
        payload: &[u8],
        destination_mac: Option<[u8; MAC_LEN]>,
    ) -> Flow {
        let mac = destination_mac.unwrap_or_else(|| self.guest_mac());
        let frame = self.udp_frame(route, payload, mac);
        self.emit(env, frame)
    }

    pub fn send_broadcast_udp(
        &self,
        env: &mut impl Env,
        route: (u32, u16, u32, u16),
        payload: &[u8],
    ) -> Flow {
        self.send_udp(env, route, payload, Some(BROADCAST_MAC))
    }

    pub fn send_tcp(&self, env: &mut impl Env, out: &TcpOut, segment: &TcpSegment<'_>) -> Flow {
        let frame = self.tcp_frame(out, segment, None);
        self.emit(env, frame)
    }

    pub fn tcp_frame(&self, out: &TcpOut, segment: &TcpSegment<'_>, queue: Option<&ByteQueue>) -> Vec<u8> {
        let header = TCP_HEADER + segment.options.len();
        let length = header + segment.payload_len;
        let mut frame = self.ip_frame(out.remote, crate::addr::GUEST, PROTO_TCP, length);
        put16(&mut frame, FRAME_TCP_SPORT, out.remote_port);
        put16(&mut frame, FRAME_TCP_DPORT, out.guest_port);
        put32(&mut frame, FRAME_TCP_SEQ, segment.seq);
        let acknowledged = if segment.flags & ACK == 0 { 0 } else { out.rcv_nxt };
        put32(&mut frame, FRAME_TCP_ACK, acknowledged);
        let words = low16(widen(header / TCP_OFFSET_UNIT));
        put(
            &mut frame,
            FRAME_TCP_OFFSET,
            &[u8::try_from(words << TCP_OFFSET_SHIFT).unwrap_or_default(), segment.flags],
        );
        put16(&mut frame, FRAME_TCP_WINDOW, segment.window);
        put(&mut frame, FRAME_TCP_OPTIONS, segment.options);
        if let Some(queue) = queue.filter(|_| segment.payload_len > 0) {
            let offset =
                usize::try_from(segment.seq.wrapping_sub(out.snd_una).cast_signed()).unwrap_or_default();
            put(&mut frame, IP_END + header, &queue.range(offset, segment.payload_len));
        }
        let checksum = Self::l4_checksum(&frame, out.remote, crate::addr::GUEST, PROTO_TCP, length);
        put16(&mut frame, FRAME_TCP_CHECKSUM, checksum);
        frame
    }

    pub fn echo_reply(&self, env: &mut impl Env, message: &[u8], source: u32, destination: u32) -> Flow {
        let mut frame = self.ip_frame(source, destination, PROTO_ICMP, message.len());
        put(&mut frame, FRAME_ICMP, message);
        put(&mut frame, FRAME_ICMP, &[ICMP_ECHO_REPLY]);
        put16(&mut frame, FRAME_ICMP_CHECKSUM, 0);
        let checksum = fold(sum16(sub(&frame, FRAME_ICMP, FRAME_ICMP + message.len()), 0));
        put16(&mut frame, FRAME_ICMP_CHECKSUM, checksum);
        self.emit(env, frame)
    }

    pub fn icmp_unreachable(
        &self,
        env: &mut impl Env,
        quote: &[u8],
        packet: (u32, u32),
        code: u8,
        mtu: u32,
    ) -> Flow {
        let (source, destination) = packet;
        let length = ICMP_HEADER + quote.len();
        let mut frame = self.ip_frame(destination, source, PROTO_ICMP, length);
        put(&mut frame, FRAME_ICMP, &[ICMP_UNREACHABLE, code]);
        put16(&mut frame, FRAME_ICMP_MTU, low16(u64::from(mtu)));
        put(&mut frame, FRAME_UDP_PAYLOAD, quote);
        let checksum = fold(sum16(sub(&frame, FRAME_ICMP, FRAME_ICMP + length), 0));
        put16(&mut frame, FRAME_ICMP_CHECKSUM, checksum);
        self.emit(env, frame)
    }

    pub fn host_unreachable(&self, env: &mut impl Env, quote: &[u8], source: u32) -> Flow {
        self.icmp_unreachable(env, quote, (source, crate::addr::GATEWAY), ICMP_CODE_HOST, 0)
    }
}
