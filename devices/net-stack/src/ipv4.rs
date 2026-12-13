use crate::addr::{
    BROADCAST, DNS, GATEWAY, GUEST, QUAD100, backend_host, in_backend_names, is_multicast, own_range,
};
use crate::dhcp;
use crate::dns::{self, Query};
use crate::env::Env;
use crate::flow::Flow;
use crate::proto::{
    ACK, ETH_HEADER, ETH_SOURCE, FRAGMENT_MASK, ICMP_CODE_HOST, ICMP_CODE_PORT, ICMP_CODE_PROHIBITED,
    ICMP_ECHO_REQUEST, ICMP_HEADER, IP_DESTINATION, IP_END, IP_FRAGMENT, IP_HEADER_WORDS_MASK, IP_PROTOCOL,
    IP_SOURCE, IP_TOTAL, IP_VERSION, IP_VERSION_SHIFT, IP_WORD, IPV4, PROTO_ICMP, PROTO_TCP, PROTO_UDP,
    QUOTE_L4_BYTES, SYN, TCP_DPORT, TCP_FLAGS, TCP_HEADER, TCP_SPORT, UDP_DPORT, UDP_HEADER, UDP_LENGTH,
    UDP_SPORT,
};
use crate::stack::{Echo, Stack};
use crate::udp::Datagram;
use crate::wire::{array_at, be16, be32, byte, sub};

const DHCP_SERVER_PORT: u16 = 67;
const DNS_PORT: u16 = 53;
const MAX_PINGS: usize = 64;
const MAC_FROM: usize = ETH_SOURCE;

struct Packet {
    source: u32,
    destination: u32,
    protocol: u8,
    l4: usize,
    end: usize,
}

impl Stack {
    pub fn ipv4(&self, env: &mut impl Env, frame: &[u8]) -> Flow {
        if frame.len() < IP_END || byte(frame, IP_VERSION)? >> IP_VERSION_SHIFT != IPV4 {
            return Ok(());
        }
        let header = usize::from(byte(frame, IP_VERSION)? & IP_HEADER_WORDS_MASK) * IP_WORD;
        let total = usize::from(be16(frame, IP_TOTAL)?);
        let l4 = ETH_HEADER + header;
        let end = if total == 0 { frame.len() } else { frame.len().min(ETH_HEADER + total) };
        if end < l4 {
            return Ok(());
        }
        let packet = Packet {
            source: be32(frame, IP_SOURCE)?,
            destination: be32(frame, IP_DESTINATION)?,
            protocol: byte(frame, IP_PROTOCOL)?,
            l4,
            end,
        };
        self.route(env, frame, &packet)
    }

    fn route(&self, env: &mut impl Env, frame: &[u8], packet: &Packet) -> Flow {
        let has_tunnel = self.core.config.has_tunnel;
        if has_tunnel && !own_range(packet.destination) && env.tunnel_routes(packet.destination)? {
            self.core.learn_guest_mac(array_at(frame, MAC_FROM));
            return self.tunnel_claimed(env, frame, packet);
        }
        let refused_name =
            in_backend_names(packet.destination) && has_tunnel && env.tunnel_exit_dns()?.is_some();
        if refused_name {
            return self.refuse_backend_name(env, frame, packet);
        }
        if be16(frame, IP_FRAGMENT)? & FRAGMENT_MASK != 0 {
            return Ok(());
        }
        self.core.learn_guest_mac(array_at(frame, MAC_FROM));
        match packet.protocol {
            PROTO_TCP => {
                self.tcp.receive(&self.core, env, frame, (packet.destination, packet.l4, packet.end))
            }
            PROTO_UDP => self.udp_input(env, frame, packet),
            PROTO_ICMP => self.icmp_input(env, frame, packet),
            _ => Ok(()),
        }
    }

    fn tunnel_claimed(&self, env: &mut impl Env, frame: &[u8], packet: &Packet) -> Flow {
        let span = (packet.l4, packet.end);
        if packet.source == GUEST || (env.tunnel_ipv4()? != 0 && packet.source == env.tunnel_ipv4()?) {
            return self.tunnel_output(env, frame, span, packet.source);
        }
        self.core.tunnel_stats.bad_source.bump();
        Ok(())
    }

    fn refuse_backend_name(&self, env: &mut impl Env, frame: &[u8], packet: &Packet) -> Flow {
        self.core.tunnel_stats.no_route.bump();
        let flags = frame.get(packet.l4 + TCP_FLAGS).copied().unwrap_or_default();
        if packet.protocol == PROTO_TCP && packet.end - packet.l4 >= TCP_HEADER && flags & (SYN | ACK) != SYN
        {
            let key = (
                be16(frame, packet.l4 + TCP_SPORT)?,
                packet.destination,
                be16(frame, packet.l4 + TCP_DPORT)?,
            );
            self.tcp.close_key(&self.core, env, key)?;
            return self.tcp.receive(&self.core, env, frame, (packet.destination, packet.l4, packet.end));
        }
        let quote = sub(frame, ETH_HEADER, packet.end.min(packet.l4 + QUOTE_L4_BYTES));
        self.core.icmp_unreachable(env, quote, (packet.source, GATEWAY), ICMP_CODE_HOST, 0)
    }

    fn icmp_input(&self, env: &mut impl Env, frame: &[u8], packet: &Packet) -> Flow {
        let (l4, end) = (packet.l4, packet.end);
        if frame.get(l4) != Some(&ICMP_ECHO_REQUEST) || end - l4 < ICMP_HEADER {
            return Ok(());
        }
        let (source, destination) = (packet.source, packet.destination);
        if destination == GATEWAY || destination == DNS {
            return self.core.echo_reply(env, sub(frame, l4, end), destination, source);
        }
        let Some(host) =
            backend_host(destination, self.core.config.host_loopback, self.core.config.has_tunnel)
        else {
            return Ok(());
        };
        if !env.ping_supported()? {
            let quote = sub(frame, ETH_HEADER, l4 + QUOTE_L4_BYTES);
            return self.core.icmp_unreachable(env, quote, (source, GATEWAY), ICMP_CODE_PROHIBITED, 0);
        }
        if self.pings_in_flight() >= MAX_PINGS {
            return Ok(());
        }
        let token = self.core.token();
        let message = sub(frame, l4, end).to_vec();
        self.pings.borrow_mut().insert(token, Echo { message, source, destination });
        env.ping(token, &host).inspect_err(|_| {
            self.pings.borrow_mut().remove(&token);
            self.core.release_token(token);
        })
    }

    fn udp_input(&self, env: &mut impl Env, frame: &[u8], packet: &Packet) -> Flow {
        let (l4, end) = (packet.l4, packet.end);
        if end - l4 < UDP_HEADER {
            return Ok(());
        }
        let source_port = be16(frame, l4 + UDP_SPORT)?;
        let destination_port = be16(frame, l4 + UDP_DPORT)?;
        let declared = usize::from(be16(frame, l4 + UDP_LENGTH)?);
        let payload = sub(frame, l4 + UDP_HEADER, end.min(l4 + declared));
        let (source, destination) = (packet.source, packet.destination);
        if destination_port == DHCP_SERVER_PORT {
            return dhcp::input(&self.core, env, payload);
        }
        let dns_server = destination == DNS
            || destination == GATEWAY
            || (destination == QUAD100 && self.core.config.has_tunnel);
        if destination_port == DNS_PORT && dns_server {
            if let Some(question) = dns::parse(payload) {
                let query = Query { data: payload.to_vec(), source, source_port, destination, question };
                return self.dns.query(&self.core, env, query);
            }
            return Ok(());
        }
        if destination == BROADCAST || is_multicast(destination) {
            return Ok(());
        }
        let quote = sub(frame, ETH_HEADER, l4 + QUOTE_L4_BYTES);
        let host = if env.udp_supported()? {
            backend_host(destination, self.core.config.host_loopback, self.core.config.has_tunnel)
        } else {
            None
        };
        match host {
            None => self.core.icmp_unreachable(env, quote, (source, destination), ICMP_CODE_PORT, 0),
            Some(host) => {
                let datagram =
                    Datagram { quote, source_port, destination, destination_port, host: &host, payload };
                self.udp.forward(&self.core, env, &datagram)
            }
        }
    }
}
