use crate::addr::{GATEWAY, GATEWAY_MAC, GUEST, own_range};
use crate::env::{Egress, Env};
use crate::flow::Flow;
use crate::proto::{
    ETH_HEADER, ETH_SOURCE, ETH_TYPE, ETHER_IPV4, ICMP_CODE_FRAGMENTATION, IP_DESTINATION, IP_HEADER,
    PROTO_UDP, QUOTE_L4_BYTES,
};
use crate::stack::Stack;
use crate::stats::TunnelMode;
use crate::wire::{be16, be32, put, put16, sub, widen};

const TOTAL_LENGTH_AT: usize = 2;
const PROTOCOL_AT: usize = 9;
const SOURCE_AT: usize = 12;
const MIN_PACKET: usize = IP_HEADER;
const LENGTH_FIELD_END: usize = 4;

impl Stack {
    pub fn tunnel_output(&self, env: &mut impl Env, frame: &[u8], span: (usize, usize), source: u32) -> Flow {
        let (l4, end) = span;
        let stats = &self.core.tunnel_stats;
        let mtu = env.tunnel_mtu()?;
        let quote = sub(frame, ETH_HEADER, end.min(l4 + QUOTE_L4_BYTES));
        if env.tunnel_ipv4()? == 0 {
            stats.no_route.bump();
            return self.core.host_unreachable(env, quote, source);
        }
        let rewrite = source == GUEST;
        let packet = sub(frame, ETH_HEADER, end).to_vec();
        let tunnel_address = env.tunnel_ipv4()?;
        let packets = match env.tunnel_egress(&packet, tunnel_address, mtu)? {
            Egress::Dropped => return Ok(()),
            Egress::FragmentationNeeded => {
                stats.frag_needed.bump();
                return self.core.icmp_unreachable(
                    env,
                    quote,
                    (source, GATEWAY),
                    ICMP_CODE_FRAGMENTATION,
                    mtu,
                );
            }
            Egress::Packets { packets, segmented, fragmented } => {
                stats.segmented.add(u64::from(segmented));
                stats.fragmented.add(u64::from(fragmented));
                packets
            }
        };
        let hairpin = rewrite && be32(frame, IP_DESTINATION)? == env.tunnel_ipv4()?;
        if rewrite && !hairpin {
            if let Some(first) = packets.first() {
                env.tunnel_note(first)?;
            }
        } else if !rewrite {
            stats.passed.add(widen(packets.len()));
        }
        for packet in &packets {
            if hairpin {
                self.tunnel_input(env, packet, true)?;
            } else if !self.send_through_tunnel(env, packet, quote, source)? {
                return Ok(());
            }
        }
        Ok(())
    }

    fn send_through_tunnel(
        &self,
        env: &mut impl Env,
        packet: &[u8],
        quote: &[u8],
        source: u32,
    ) -> Flow<bool> {
        let stats = &self.core.tunnel_stats;
        if !env.tunnel_send(packet)? {
            stats.no_route.bump();
            self.core.host_unreachable(env, quote, source)?;
            return Ok(false);
        }
        stats.tx.bump();
        stats.tx_bytes.add(widen(packet.len()));
        Ok(true)
    }

    pub fn tunnel_input(&self, env: &mut impl Env, packet: &[u8], hairpin: bool) -> Flow {
        let stats = &self.core.tunnel_stats;
        let total = if packet.len() >= LENGTH_FIELD_END {
            packet.len().min(usize::from(be16(packet, TOTAL_LENGTH_AT)?))
        } else {
            0
        };
        let source = if total >= MIN_PACKET { be32(packet, SOURCE_AT)? } else { 0 };
        if total < MIN_PACKET || own_range(source) || (source == env.tunnel_ipv4()? && !hairpin) {
            stats.dropped.bump();
            return Ok(());
        }
        let trimmed = sub(packet, 0, total);
        let protocol = packet.get(PROTOCOL_AT).copied();
        let for_a_forward = self.dns.has_forwards() && protocol == Some(PROTO_UDP);
        if for_a_forward && self.dns.accept_reply(&self.core, env, trimmed, source)? {
            return Ok(());
        }
        self.deliver_to_guest(env, packet, total, hairpin)
    }

    fn deliver_to_guest(&self, env: &mut impl Env, packet: &[u8], total: usize, hairpin: bool) -> Flow {
        let stats = &self.core.tunnel_stats;
        let mut frame = vec![0; ETH_HEADER + total];
        put(&mut frame, 0, &self.core.guest_mac());
        put(&mut frame, ETH_SOURCE, &GATEWAY_MAC);
        put16(&mut frame, ETH_TYPE, ETHER_IPV4);
        put(&mut frame, ETH_HEADER, sub(packet, 0, total));
        let owned = env.tunnel_ipv4()? != 0 && env.tunnel_guest_address()? == env.tunnel_ipv4()?;
        stats.mode.set(if owned { TunnelMode::Address } else { TunnelMode::Rewrite });
        let pass = owned && !hairpin && !env.tunnel_rewritten(packet)?;
        let mtu = env.tunnel_mtu()?;
        if !Self::admit(env, frame.get_mut(ETH_HEADER..).unwrap_or_default(), pass, mtu)? {
            stats.dropped.bump();
            return Ok(());
        }
        if pass {
            stats.passed.bump();
        }
        stats.rx.bump();
        stats.rx_bytes.add(widen(total));
        self.core.emit(env, frame)
    }

    fn admit(env: &mut impl Env, ip: &mut [u8], pass: bool, mtu: u32) -> Flow<bool> {
        if env.tunnel_ipv4()? == 0 {
            return Ok(false);
        }
        let tunnel_address = env.tunnel_ipv4()?;
        if pass {
            env.tunnel_pass(ip, tunnel_address, mtu)
        } else {
            env.tunnel_ingress(ip, tunnel_address, GUEST, mtu)
        }
    }
}
