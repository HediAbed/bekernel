use crate::stack::Stack;

const ERROR_ABSENT: u8 = 0;
const ERROR_PRESENT: u8 = 1;

#[must_use]
pub fn stat_words(stack: &Stack) -> Vec<u8> {
    let words = stack.core.stats.words().into_iter().chain(stack.core.tunnel_stats.words());
    words.flat_map(u64::to_le_bytes).collect()
}

#[must_use]
pub fn tcp_keys(stack: &Stack) -> Vec<u8> {
    let key_bytes = |(guest_port, remote, port): (u16, u32, u16)| {
        [&guest_port.to_be_bytes()[..], &remote.to_be_bytes(), &port.to_be_bytes()].concat()
    };
    stack.tcp.keys().into_iter().flat_map(key_bytes).collect()
}

#[must_use]
pub fn udp_listing(stack: &Stack) -> Vec<u8> {
    let entry_bytes = |(key, last_active): (crate::udp::UdpKey, f64)| {
        [
            &key.guest_port.to_be_bytes()[..],
            &key.remote.to_be_bytes(),
            &key.port.to_be_bytes(),
            &last_active.to_be_bytes(),
        ]
        .concat()
    };
    stack.udp.listing().into_iter().flat_map(entry_bytes).collect()
}

#[must_use]
pub fn forward_ports(stack: &Stack) -> Vec<u8> {
    stack.dns.forward_ports().into_iter().flat_map(u16::to_be_bytes).collect()
}

#[must_use]
pub fn vitals(stack: &Stack) -> Vec<u8> {
    let mut bytes = stack.core.guest_mac().to_vec();
    bytes.extend(stack.core.ip_id().to_be_bytes());
    match stack.udp.last_error() {
        Some(message) => {
            bytes.push(ERROR_PRESENT);
            bytes.extend(message.into_bytes());
        }
        None => bytes.push(ERROR_ABSENT),
    }
    bytes
}
