use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use thiserror::Error;

use crate::{interfaces::Interfaces, prefix::Prefix};

const SMTP_PORT: u16 = 25;
const BLOCKED_PORTS: [u16; 1] = [SMTP_PORT];

const EMBEDDED_SLOTS: usize = 2;
const TEREDO_PREFIX: Prefix = Prefix::v6(0x2001, 0, 0, 32);
const SIXTOFOUR_PREFIX: Prefix = Prefix::v6(0x2002, 0, 0, 16);
const WELL_KNOWN_NAT64_PREFIX: Prefix = Prefix::v6(0x0064, 0xff9b, 0, 96);
const LOCAL_NAT64_PREFIX: Prefix = Prefix::v6(0x0064, 0xff9b, 1, 48);
const GLOBAL_UNICAST_PREFIX: Prefix = Prefix::v6(0x2000, 0, 0, 3);

const RESTRICTED_V4_PREFIXES: [Prefix; 8] = [
    Prefix::v4(0, 0, 0, 0, 8),
    Prefix::v4(100, 64, 0, 0, 10),
    Prefix::v4(192, 0, 0, 0, 24),
    Prefix::v4(192, 0, 2, 0, 24),
    Prefix::v4(198, 18, 0, 0, 15),
    Prefix::v4(198, 51, 100, 0, 24),
    Prefix::v4(203, 0, 113, 0, 24),
    Prefix::v4(240, 0, 0, 0, 4),
];

const RESTRICTED_V6_PREFIXES: [Prefix; 3] =
    [Prefix::v6(0x2001, 0, 0, 23), Prefix::v6(0x2001, 0xdb8, 0, 32), Prefix::v6(0x3fff, 0, 0, 20)];

#[derive(Debug, Clone)]
pub struct Policy {
    allow_loopback: bool,
    interfaces: Interfaces,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum Denial {
    #[error("destination port {0} is blocked")]
    Port(u16),
    #[error("destination address {0} is blocked")]
    Address(IpAddr),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum AddressClass {
    Public,
    Loopback,
    Restricted,
}

impl Policy {
    #[must_use]
    pub fn strict() -> Self {
        Self { allow_loopback: false, interfaces: Interfaces::empty() }
    }

    #[must_use]
    pub fn loopback_allowed() -> Self {
        Self { allow_loopback: true, interfaces: Interfaces::empty() }
    }

    #[must_use]
    pub fn with_interfaces(self, interfaces: Interfaces) -> Self {
        Self { interfaces, ..self }
    }

    pub fn check_port(&self, port: u16) -> Result<(), Denial> {
        if BLOCKED_PORTS.contains(&port) { Err(Denial::Port(port)) } else { Ok(()) }
    }

    pub fn check_address(&self, address: IpAddr) -> Result<(), Denial> {
        let allowed = match classify(address) {
            AddressClass::Public => !self.is_host_network(address),
            AddressClass::Loopback => self.allow_loopback,
            AddressClass::Restricted => false,
        };
        if allowed { Ok(()) } else { Err(Denial::Address(address)) }
    }

    fn is_host_network(&self, address: IpAddr) -> bool {
        candidates(address).any(|candidate| self.interfaces.contains(candidate))
    }
}

fn candidates(address: IpAddr) -> impl Iterator<Item = IpAddr> {
    let embedded = match address {
        IpAddr::V6(v6) => embedded_addresses(v6),
        IpAddr::V4(_) => [None; EMBEDDED_SLOTS],
    };
    std::iter::once(address).chain(embedded.into_iter().flatten().map(IpAddr::V4))
}

fn classify(address: IpAddr) -> AddressClass {
    match address {
        IpAddr::V4(v4) => classify_v4(v4),
        IpAddr::V6(v6) => classify_v6(v6),
    }
}

fn classify_v4(address: Ipv4Addr) -> AddressClass {
    if address.is_loopback() {
        return AddressClass::Loopback;
    }
    let restricted = address.is_unspecified()
        || address.is_private()
        || address.is_link_local()
        || address.is_multicast()
        || address.is_broadcast()
        || RESTRICTED_V4_PREFIXES.iter().any(|prefix| prefix.contains(IpAddr::V4(address)));
    if restricted { AddressClass::Restricted } else { AddressClass::Public }
}

fn classify_v6(address: Ipv6Addr) -> AddressClass {
    if address.is_loopback() {
        return AddressClass::Loopback;
    }
    let embedded = embedded_addresses(address);
    if let Some(class) = embedded.into_iter().flatten().map(classify_v4).max() {
        return class;
    }
    let ip = IpAddr::V6(address);
    let routable = GLOBAL_UNICAST_PREFIX.contains(ip)
        && !RESTRICTED_V6_PREFIXES.iter().any(|prefix| prefix.contains(ip));
    if routable { AddressClass::Public } else { AddressClass::Restricted }
}

fn embedded_addresses(address: Ipv6Addr) -> [Option<Ipv4Addr>; EMBEDDED_SLOTS] {
    let ip = IpAddr::V6(address);
    let [_, second, third, fourth, fifth, sixth, seventh, eighth] = address.segments();
    if WELL_KNOWN_NAT64_PREFIX.contains(ip) {
        return [Some(from_segments(seventh, eighth)), None];
    }
    if LOCAL_NAT64_PREFIX.contains(ip) {
        return [Some(local_nat64_embedded(fourth, fifth, sixth)), None];
    }
    if SIXTOFOUR_PREFIX.contains(ip) {
        return [Some(from_segments(second, third)), None];
    }
    if TEREDO_PREFIX.contains(ip) {
        return [Some(from_segments(third, fourth)), Some(from_segments(!seventh, !eighth))];
    }
    [address.to_ipv4_mapped(), None]
}

fn from_segments(high: u16, low: u16) -> Ipv4Addr {
    let [first, second] = high.to_be_bytes();
    let [third, fourth] = low.to_be_bytes();
    Ipv4Addr::new(first, second, third, fourth)
}

fn local_nat64_embedded(first_pair: u16, reserved_and_third: u16, fourth_pair: u16) -> Ipv4Addr {
    let [first, second] = first_pair.to_be_bytes();
    let [_, third] = reserved_and_third.to_be_bytes();
    let [fourth, _] = fourth_pair.to_be_bytes();
    Ipv4Addr::new(first, second, third, fourth)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interfaces::InterfaceTable;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    const PUBLIC: [&str; 19] = [
        "93.184.216.34",
        "8.8.8.8",
        "1.1.1.1",
        "172.15.255.255",
        "172.32.0.1",
        "100.63.255.255",
        "100.128.0.1",
        "192.169.0.1",
        "198.17.255.255",
        "198.20.0.1",
        "223.255.255.255",
        "2606:4700:4700::1111",
        "2001:4860:4860::8888",
        "2a00:1450:4001::1",
        "::ffff:8.8.8.8",
        "64:ff9b::808:808",
        "2002:808:808::1",
        "64:ff9b:1:808:8:800:0:0",
        "2001:0:808:808::f7f7:f7f6",
    ];

    const RESTRICTED: [&str; 62] = [
        "10.0.0.1",
        "10.255.255.255",
        "172.16.0.1",
        "172.31.255.255",
        "192.168.0.1",
        "192.168.255.255",
        "169.254.0.1",
        "169.254.169.254",
        "100.64.0.1",
        "100.127.255.255",
        "0.0.0.0",
        "0.1.2.3",
        "224.0.0.1",
        "239.255.255.255",
        "240.0.0.1",
        "255.255.255.255",
        "192.0.0.1",
        "192.0.0.255",
        "192.0.2.1",
        "198.18.0.1",
        "198.19.255.254",
        "198.51.100.7",
        "203.0.113.9",
        "::",
        "ff02::1",
        "ff00::",
        "fe80::1",
        "febf::1",
        "fec0::1",
        "feff::1",
        "fc00::1",
        "fd12:3456::1",
        "100::1",
        "100::ffff",
        "2001:db8::1",
        "2001:db8:ffff::1",
        "2001:2::1",
        "2001:10::1",
        "3fff::1",
        "3fff:fff::1",
        "4000::1",
        "::8.8.8.8",
        "::ffff:10.0.0.1",
        "::ffff:192.168.1.1",
        "::ffff:172.16.0.1",
        "::ffff:169.254.169.254",
        "::ffff:100.64.0.1",
        "::ffff:0.0.0.0",
        "::ffff:224.0.0.1",
        "::ffff:255.255.255.255",
        "::ffff:198.18.0.1",
        "64:ff9b::a00:1",
        "64:ff9b::c612:1",
        "2002:a00:1::1",
        "2002:c0a8:101::1",
        "2002:a9fe:a9fe::1",
        "2002:c612:1::1",
        "2001:0:a00:1::1",
        "2001:0:808:808:0:0:f5ff:fffe",
        "64:ff9b:1:a00:0:100:0:0",
        "64:ff9b:1:a9fe:0:100:0:0",
        "64:ff9b:1:c0a8:1:100:0:0",
    ];

    const LOOPBACK: [&str; 7] = [
        "127.0.0.1",
        "127.1.2.3",
        "::1",
        "::ffff:127.0.0.1",
        "64:ff9b::7f00:1",
        "2002:7f00:1::1",
        "64:ff9b:1:7f00:0:100:0:0",
    ];

    #[test]
    fn public_addresses_are_accepted_by_both_policies() {
        for text in PUBLIC {
            assert_eq!(Policy::strict().check_address(ip(text)), Ok(()), "{text}");
            assert_eq!(Policy::loopback_allowed().check_address(ip(text)), Ok(()), "{text}");
        }
    }

    #[test]
    fn restricted_classes_are_refused_even_when_loopback_is_allowed() {
        for text in RESTRICTED {
            let denied = Err(Denial::Address(ip(text)));
            assert_eq!(Policy::strict().check_address(ip(text)), denied, "{text}");
            assert_eq!(Policy::loopback_allowed().check_address(ip(text)), denied, "{text}");
        }
    }

    #[test]
    fn loopback_in_every_spelling_is_refused_by_the_strict_policy() {
        for text in LOOPBACK {
            assert_eq!(Policy::strict().check_address(ip(text)), Err(Denial::Address(ip(text))), "{text}");
        }
    }

    #[test]
    fn loopback_is_accepted_only_when_explicitly_allowed() {
        for text in LOOPBACK {
            assert_eq!(Policy::loopback_allowed().check_address(ip(text)), Ok(()), "{text}");
        }
    }

    #[test]
    fn smtp_port_is_refused_and_others_are_accepted() {
        for policy in [Policy::strict(), Policy::loopback_allowed()] {
            assert_eq!(policy.check_port(25), Err(Denial::Port(25)));
            for port in [1, 24, 26, 80, 443, 587, 65535] {
                assert_eq!(policy.check_port(port), Ok(()), "{port}");
            }
        }
    }

    fn host_with(prefixes: &[Prefix]) -> Policy {
        Policy::strict().with_interfaces(Interfaces::fixed(InterfaceTable::new(prefixes.to_vec())))
    }

    #[test]
    fn host_own_addresses_and_their_on_link_prefixes_are_refused() {
        let policy = host_with(&[Prefix::new(ip("8.8.4.17"), 24), Prefix::new(ip("2606:4700:4700::5"), 64)]);
        for text in ["8.8.4.17", "8.8.4.1", "8.8.4.254", "2606:4700:4700::5", "2606:4700:4700:0:1:2:3:4"] {
            assert_eq!(policy.check_address(ip(text)), Err(Denial::Address(ip(text))), "{text}");
        }
    }

    #[test]
    fn addresses_off_the_host_prefixes_stay_reachable() {
        let policy = host_with(&[Prefix::new(ip("8.8.4.17"), 24), Prefix::new(ip("2606:4700:4700::5"), 64)]);
        for text in ["8.8.5.1", "8.8.3.255", "2606:4700:4701::1", "2606:4700:4700:1::1"] {
            assert_eq!(policy.check_address(ip(text)), Ok(()), "{text}");
        }
    }

    #[test]
    fn host_addresses_are_refused_through_every_embedded_spelling() {
        let policy = host_with(&[Prefix::new(ip("8.8.4.4"), 32)]);
        for text in [
            "::ffff:8.8.4.4",
            "64:ff9b::808:404",
            "2002:808:404::1",
            "2001:0:808:404::f7f7:fbfb",
            "64:ff9b:1:808:4:400:0:0",
        ] {
            assert_eq!(policy.check_address(ip(text)), Err(Denial::Address(ip(text))), "{text}");
        }
    }

    #[test]
    fn interface_prefixes_do_not_override_loopback_permission() {
        let policy = Policy::loopback_allowed()
            .with_interfaces(Interfaces::fixed(InterfaceTable::new(vec![Prefix::new(ip("127.0.0.1"), 8)])));
        assert_eq!(policy.check_address(ip("127.0.0.1")), Ok(()));
    }
}
